// The CI plan: which jobs a change needs. ci.yml's `plan` job runs it; anyone can run it locally to see what CI will do:
//
//   bun tools/ci-plan/plan.ts                     what this branch changes against origin/main
//   bun tools/ci-plan/plan.ts --base A --head B   between two commits
//   bun tools/ci-plan/plan.ts --full "reason"     everything
//   bun tools/ci-plan/plan.ts --mac-checks        only the parts of `cargo xtask mac-check` the change reaches, one a
//                                                 line (.githooks/pre-push; CI has no macOS job)
//
// In CI it also writes the plan to $GITHUB_OUTPUT (`plan`, and one output a matrix) and a table to $GITHUB_STEP_SUMMARY.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { type Change, decide, MAC_CHECKS, type Plan } from "./decide";
import { lockChanges, parseLock, workspace } from "./graph";

const root = resolve(import.meta.dir, "../..");

function git(...args: string[]): string {
  const r = Bun.spawnSync(["git", ...args], { cwd: root, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString().trim()}`);
  return r.stdout.toString();
}
const at = (rev: string, path: string): string | undefined => {
  const r = Bun.spawnSync(["git", "show", `${rev}:${path}`], { cwd: root, stdout: "pipe", stderr: "pipe" });
  return r.exitCode === 0 ? r.stdout.toString() : undefined;
};

/** The member folders, from the root manifest's `members` globs (a trailing `/*` or a plain folder). */
export function memberDirs(rev: string): Map<string, string> {
  const rootToml = Bun.TOML.parse(at(rev, "Cargo.toml") ?? "") as { workspace?: { members?: string[]; exclude?: string[] } };
  const out = new Map<string, string>();
  for (const m of rootToml.workspace?.members ?? []) {
    const dirs = m.endsWith("/*")
      ? git("ls-tree", "-d", "--name-only", rev, `${m.slice(0, -2)}/`).split("\n").filter(Boolean)
      : [m];
    for (const d of dirs) {
      const text = at(rev, `${d}/Cargo.toml`);
      if (text) out.set(d, text);
    }
  }
  return out;
}

/** The files a change touches. `--no-renames`: a moved file is both its old path and its new one, so the readers of the old
 * path run too (with renames detected, a fixture moved under docs/ planned nothing). */
export const DIFF = ["diff", "--name-only", "--no-renames"];

/** The release profiles a job is built in (decide.ts PROFILE_JOBS); a change to any other part of the root manifest,
 * [workspace.dependencies] included (a feature or default-features there changes every user), runs everything. */
const RELEASE_PROFILES = ["release", "release-doze", "release-app"];

/** What changed in the root Cargo.toml between two revisions. */
export function rootManifestChange(base: string, head: string): Change["rootManifest"] {
  return classifyRootManifest(at(base, "Cargo.toml") ?? "", at(head, "Cargo.toml") ?? "");
}

/** What changed between two texts of the root Cargo.toml (pure, for the tests). */
export function classifyRootManifest(before: string, after: string): Change["rootManifest"] {
  const a = Bun.TOML.parse(before) as Record<string, unknown>;
  const b = Bun.TOML.parse(after) as Record<string, unknown>;
  const same = (x: unknown, y: unknown) => JSON.stringify(x) === JSON.stringify(y);
  if (same(a, b)) return { kind: "none" };
  const prof = (t: Record<string, unknown>) => (t.profile ?? {}) as Record<string, unknown>;
  const rest = (t: Record<string, unknown>) => ({ ...t, profile: { ...prof(t), ...Object.fromEntries(RELEASE_PROFILES.map((p) => [p, undefined])) } });
  if (!same(rest(a), rest(b))) return { kind: "other" };
  const profiles = RELEASE_PROFILES.filter((p) => !same(prof(a)[p], prof(b)[p]));
  return { kind: "profile", profiles };
}

/** The crates with a fuzz workspace (crates/<name>/fuzz). */
export function fuzzCrates(): string[] {
  return readdirSync(join(root, "crates")).filter((c) => existsSync(join(root, "crates", c, "fuzz", "Cargo.toml"))).sort();
}

/** Each fuzz workspace's members by path (`name = { path = "../../other" }`), from its own fuzz/Cargo.toml. */
export function fuzzDeps(crates: string[]): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const c of crates) {
    const text = readFileSync(join(root, "crates", c, "fuzz", "Cargo.toml"), "utf8");
    out[c] = [...text.matchAll(/^([A-Za-z0-9_-]+)\s*=\s*\{[^}\n]*path\s*=\s*"([^"]+)"/gm)].map((m) => m[1]);
  }
  return out;
}

export function planFor(base: string, head: string, full?: string): Plan {
  const files = base === head ? [] : git(...DIFF, `${base}...${head}`).split("\n").filter(Boolean);
  const headLock = parseLock(at(head, "Cargo.lock") ?? "");
  const ws = workspace(headLock, memberDirs(head));
  const baseLockText = at(base, "Cargo.lock");
  const lockChanged = files.includes("Cargo.lock");
  const lc = lockChanged && baseLockText ? lockChanges(parseLock(baseLockText), headLock) : { packages: [], members: new Set<string>() };
  const rootManifest = files.includes("Cargo.toml") ? rootManifestChange(base, head) : { kind: "none" as const };
  const fz = fuzzCrates();
  return decide(ws, fz, { files, lockMembers: lc.members, lockChanged, rootManifest, full, fuzzDeps: fuzzDeps(fz) });
}

/** The fuzz crates in `n` shards of about equal target count (each crate whole, so its build is shared). */
export function shards(crates: string[], n: number): { shard: number; crates: string }[] {
  const out = Array.from({ length: n }, (_, i) => ({ shard: i + 1, crates: [] as string[], weight: 0 }));
  const weight = (c: string) => readdirSync(join(root, "crates", c, "fuzz", "fuzz_targets")).length;
  for (const c of [...crates].sort((a, b) => weight(b) - weight(a))) {
    const s = out.reduce((a, b) => (b.weight < a.weight ? b : a));
    s.crates.push(c);
    s.weight += weight(c);
  }
  return out.filter((s) => s.crates.length).map((s) => ({ shard: s.shard, crates: s.crates.sort().join(" ") }));
}

/** At most `n` of a list, then how many more: a change that deletes a folder can name thousands of files. */
function listed(files: string[], n = 20): string {
  return files.length > n ? `${files.slice(0, n).join(", ")} and ${files.length - n} more` : files.join(", ");
}

/** The plan as CI passes it between jobs (all-green reads it from an environment variable, whose size is bounded): the
 * unplaced files are cut to the first 20 and their count. */
export function compact(p: Plan): Plan & { unplacedCount: number } {
  return { ...p, unplaced: p.unplaced.slice(0, 20), unplacedCount: p.unplaced.length };
}

function summary(p: Plan): string {
  const rows = Object.entries(p.jobs).map(([name, j]) => `| ${name} | ${j.run ? "runs" : "skipped"} | ${j.why} |`);
  const mac = MAC_CHECKS.filter((n) => p.mac[n].run);
  return [
    `### CI plan: ${p.full ? "everything" : "selective"}`,
    "",
    p.why,
    "",
    p.changed.length && !p.full ? `Changed crates: ${p.changed.join(", ")}` : "",
    p.unplaced.length ? `Files no rule places (so everything runs): ${listed(p.unplaced)}` : "",
    "",
    "| Job | | Why |",
    "|---|---|---|",
    ...rows,
    "",
    mac.length ? `On a Mac before the push, not in CI (\`cargo xtask mac-check\`): ${mac.map((n) => `${n} (${p.mac[n].why})`).join("; ")}` : "Nothing here needs a Mac's check.",
    "",
  ].join("\n");
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  const opt = (name: string) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : undefined;
  };
  const head = opt("--head") ?? "HEAD";
  const base = opt("--base") ?? git("merge-base", "origin/main", head).trim();
  const p = planFor(base, head, opt("--full"));
  if (args.includes("--mac-checks")) {
    for (const n of MAC_CHECKS) if (p.mac[n].run) console.log(n);
    process.exit(0);
  }
  const out = process.env.GITHUB_OUTPUT;
  if (out) {
    const lines = [
      `plan=${JSON.stringify(compact(p))}`,
      `crates=${p.crates.filter((c) => c !== "doze-app").map((c) => `-p ${c}`).join(" ")}`,
      `modules=${p.modules.join(" ")}`,
      `fuzz_matrix=${JSON.stringify({ include: shards(p.fuzz, p.full ? 3 : 1) })}`,
      `os_pkgs=${p.osPkgs.join(" ")}`,
      `check_scope=${p.checkScope}`,
      ...Object.entries(p.jobs).map(([name, j]) => `run_${name.replaceAll("-", "_")}=${j.run}`),
      ...Object.entries(p.check).map(([k, v]) => `check_${k}=${v}`),
    ];
    await Bun.write(out, `${(await Bun.file(out).text().catch(() => "")) + lines.join("\n")}\n`);
  }
  if (process.env.GITHUB_STEP_SUMMARY) await Bun.write(process.env.GITHUB_STEP_SUMMARY, summary(p));
  if (args.includes("--json")) console.log(JSON.stringify(p, null, 1));
  else console.log(summary(p));
}
