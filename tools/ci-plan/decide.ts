// From what changed to what CI runs: pure, so the tests and the replay of old pull requests can call it with made-up or
// historical input.
import { closure, type Workspace } from "./graph";
import { DENY, EVERYTHING, EXTRA, INERT, SCOPED, WEIGHT_LIMITS } from "./rules";

export type Change = {
  files: string[];
  /** Members whose third-party dependencies changed in Cargo.lock. */
  lockMembers: Set<string>;
  lockChanged: boolean;
  /** The root Cargo.toml: `none`, `deps` (only [workspace.dependencies] entries, named), `profile` (only release profiles)
   * or `other` (anything else: members, lints, patches, the dev or test profile…). */
  rootManifest: { kind: "none" | "deps" | "profile" | "other"; deps?: string[] };
  /** Run everything whatever changed (the nightly run, a manual run, a change to CI itself). */
  full?: string;
};

export type JobPlan = { run: boolean; why: string };
export type Plan = {
  full: boolean;
  why: string;
  /** Members to build, lint and test (with every member that depends on them). Empty when nothing Rust changed. */
  crates: string[];
  changed: string[];
  jobs: Record<string, JobPlan>;
  /** Groups of the windows-kafka matrix to run. */
  windowsKafka: { group: string; pkgs: string }[];
  /** Module-acceptance parts to run (valkey, kvrocks, temporal, mariadb, ferret, postgres, names, hcl, kafka, aws). */
  modules: string[];
  /** Fuzz crates (crates/<name>/fuzz) whose targets run. */
  fuzz: string[];
  /** The os script's packages to run. */
  osPkgs: string[];
  /** What check lints and tests: every crate, the affected ones, or no Rust at all. */
  checkScope: "all" | "crates" | "none";
  /** Steps of check.sh beyond the per-crate ones. */
  check: { sim: boolean; kafka: boolean; codegen: boolean; themes: boolean; tools: boolean };
  /** Files no rule placed (each one made the run full). */
  unplaced: string[];
  /** Jobs that run over every crate whatever the crates say (a change to their own script or command). */
  wide: string[];
};

/** doze-os and the module protocol: .github/ci/os.sh's packages. */
export const OS_PKGS = ["doze-os", "doze-module-proto", "doze-module", "doze-module-host", "doze-module-test", "doze-module-release", "doze-resp", "doze-module-valkey", "doze-module-kvrocks", "doze-module-temporal", "doze-module-mariadb", "doze-names", "doze-control", "doze-projects", "doze-journal", "doze-display", "doze-desk", "doze-cli", "doze-doctor", "doze-logstore", "doze-bind", "doze-fetch", "doze-detect", "doze-hcl", "doze-config", "doze-engine", "doze-daemon", "doze-module-derive"];

/** Module acceptance: each part and the member whose change runs it. */
export const MODULE_PARTS: Record<string, string> = {
  valkey: "doze-module-valkey",
  kvrocks: "doze-module-kvrocks",
  temporal: "doze-module-temporal",
  mariadb: "doze-module-mariadb",
  ferret: "doze-module-ferret",
  postgres: "doze-module-postgres",
  names: "doze-names",
  hcl: "doze-hcl",
  kafka: "doze-kafka",
  aws: "doze-aws",
};

export const WINDOWS_KAFKA = [
  { group: "storage", pkgs: ["doze-fs", "doze-fs-space", "kafka-storage", "kafka-meta"] },
  { group: "wire-auth-registry", pkgs: ["kafka-wire", "kafka-auth", "kafka-registry"] },
  { group: "broker", pkgs: ["kafka-broker"] },
  { group: "server-console", pkgs: ["kafka-server", "kafka-console"] },
  { group: "module", pkgs: ["doze-kafka"] },
];

/** The binaries the weight jobs build, by job. */
export const WEIGHED = { "weight-kafka": "doze-kafka", "weight-aws": "doze-aws", "weight-doze": "doze-cli" } as const;

/** A file that only its own crate's tests compile: an integration test, bench, example or test data, a `#[cfg(test)]` module
 * (`src/**\/tests.rs` or `src/**\/tests/`; `bun tools/ci-plan/guard.ts` holds every one of those to `#[cfg(test)]`), or
 * a crate's own notes. A change there retests the crate, not the crates that depend on it. */
export function testOnly(dir: string, file: string): boolean {
  const rel = file.slice(dir.length + 1);
  return /^(tests|benches|examples|testdata)\//.test(rel) || /^src\/(.+\/)?tests(\.rs|\/)/.test(rel) || /\.md$/.test(rel);
}

/** Which member's folder holds a file, if any (the longest folder that is a prefix). */
function owner(ws: Workspace, file: string): string | undefined {
  let best: string | undefined;
  let len = -1;
  for (const [name, dir] of ws.dirs) if ((file === dir || file.startsWith(`${dir}/`)) && dir.length > len) (best = name), (len = dir.length);
  return best;
}

export function decide(ws: Workspace, fuzzCrates: string[], c: Change): Plan {
  const all = [...ws.dirs.keys()].sort();
  const direct = new Set<string>();
  /** Members changed only in what their own tests compile: retested alone. */
  const local = new Set<string>();
  /** Jobs a changed file makes run over every crate (SCOPED). */
  const wide = new Set<string>();
  const unplaced: string[] = [];
  const reasons: string[] = [];
  let full = c.full;
  let web = false;
  let consoleSrc = false;
  let tools = false;
  let weightLimits = false;
  let deny = false;
  let themes = false;
  let models = false;
  const fuzzTouched = new Set<string>();
  for (const f of c.files) {
    const extra = EXTRA.filter((e) => e.path.test(f));
    for (const e of extra) for (const m of e.members) direct.add(m);
    if (/^web\//.test(f) || /^crates\/kafka-console\/web-dist\//.test(f)) web = true;
    if (/^console\//.test(f) || /^crates\/aws-console\/web-dist\//.test(f)) consoleSrc = true;
    if (/^tools\/(machine-test|route-diag)\//.test(f)) tools = true;
    if (/^apps\/doze-app\/themes\//.test(f)) themes = true;
    if (/^models\//.test(f)) models = true;
    const fz = f.match(/^crates\/([^/]+)\/fuzz\//);
    if (fz) fuzzTouched.add(fz[1]);
    if (WEIGHT_LIMITS.test(f)) {
      weightLimits = true;
      continue;
    }
    if (DENY.test(f)) {
      deny = true;
      continue;
    }
    if (f === "Cargo.lock" || f === "Cargo.toml") continue; // read below
    const scoped = SCOPED.filter((s) => s.path.test(f));
    for (const s of scoped) for (const jn of s.jobs) wide.add(jn);
    if (!scoped.length && EVERYTHING.some((r) => r.test(f))) {
      full ??= `${f} changed (it decides how everything builds or is checked)`;
      continue;
    }
    const o = owner(ws, f);
    if (o) {
      // A fuzz crate is its own workspace: a change there runs its targets, not the crate's tests.
      if (fz) continue;
      if (testOnly(ws.dirs.get(o) as string, f)) local.add(o);
      else direct.add(o);
      continue;
    }
    if (extra.length || scoped.length || INERT.some((r) => r.test(f))) continue;
    unplaced.push(f);
  }
  if (unplaced.length) full ??= `no rule places ${unplaced.slice(0, 3).join(", ")}${unplaced.length > 3 ? "…" : ""}`;
  if (c.rootManifest.kind === "other") full ??= "the root Cargo.toml changed beyond dependencies and release profiles";
  for (const m of c.lockMembers) direct.add(m);
  if (c.rootManifest.kind === "deps") for (const d of c.rootManifest.deps ?? []) for (const m of all) if (ws.deps.get(m)?.has(d)) direct.add(m);
  const profileOnly = c.rootManifest.kind === "profile";

  const affected = new Set<string>();
  for (const d of direct) {
    if (!ws.dirs.has(d)) continue;
    affected.add(d);
    for (const r of ws.rdeps.get(d) ?? []) affected.add(r);
  }
  for (const d of local) if (ws.dirs.has(d)) affected.add(d);
  const isFull = full !== undefined;
  const crates = isFull ? all : [...affected].sort();
  const has = (n: string) => isFull || affected.has(n);
  const any = (ns: string[]) => ns.some(has);
  const rust = isFull || affected.size > 0;
  const nonApp = crates.filter((n) => n !== "doze-app");
  const job = (run: boolean, why: string, whyNot: string): JobPlan => ({ run, why: run ? why : whyNot });
  const j: Record<string, JobPlan> = {};

  if (c.lockChanged) reasons.push("Cargo.lock changed");
  j.check = job(rust || tools, isFull ? "everything" : rust ? `${nonApp.length} crates affected` : "the bun tools changed", "no Rust or checked tool changed");
  j.windows = job(nonApp.length > 0, `${nonApp.length} crates affected`, "no crate affected");
  const osPkgs = wide.has("os") || wide.has("macos-os") ? OS_PKGS : OS_PKGS.filter(has);
  j.os = job(osPkgs.length > 0, `${osPkgs.length} of the os packages affected`, "no os package affected");
  const modules = (wide.has("modules") || wide.has("macos-modules") ? Object.keys(MODULE_PARTS) : Object.entries(MODULE_PARTS).filter(([, m]) => has(m)).map(([p]) => p));
  j.modules = job(modules.length > 0, `acceptance of ${modules.join(", ")}`, "no module affected");
  const wk = WINDOWS_KAFKA.filter((g) => any(g.pkgs)).map((g) => ({ group: g.group, pkgs: g.pkgs.map((p) => `-p ${p}`).join(" ") }));
  j["windows-kafka"] = job(wk.length > 0, `groups ${wk.map((g) => g.group).join(", ")}`, "no kafka crate affected");
  j["macos-app"] = job(has("doze-app") || themes, "the app or a crate it uses changed", "the app is not affected");
  j["macos-check"] = job(nonApp.length > 0, `${nonApp.length} crates on macOS`, "no crate affected");
  j["macos-os"] = job(osPkgs.length > 0, "os packages affected", "no os package affected");
  j["macos-modules"] = job(modules.length > 0, `acceptance of ${modules.join(", ")}`, "no module affected");
  for (const [name, bin] of Object.entries(WEIGHED)) {
    // What the binary is built from: its normal and build dependencies only. A test-only change never reaches it.
    const tree = new Set([bin, ...closure(ws, bin, "builds")]);
    const inTree = [...tree].some((d) => direct.has(d));
    j[name] = job(isFull || inTree || weightLimits || profileOnly, `${bin}'s shipped build changed`, `nothing ${bin} is built from changed`);
  }
  j.web = job(isFull || web, "web/ or its committed bundle changed", "web/ unchanged");
  j["console-check"] = job(isFull || consoleSrc, "console/ or its committed bundle changed", "console/ unchanged");
  // The browser tests drive the aws console against doze-aws: they run when the console or an aws crate itself changed. A
  // core crate that only reaches doze-aws through its dependencies is held by doze-aws's own tests in check (in 60 merged
  // pull requests every e2e failure on a core-only change was a flake).
  const awsDirect = [...direct, ...local].some((d) => d.startsWith("aws-") || d === "doze-aws");
  j["console-e2e"] = job(isFull || consoleSrc || awsDirect, "the aws console or an aws crate changed", "no aws crate or console/ changed (doze-aws's own tests cover what reaches it)");
  j["supply-chain"] = job(isFull || c.lockChanged || deny || c.files.some((f) => f.endsWith("Cargo.toml")), "dependencies or deny.toml changed", "no dependency changed (the nightly run checks new advisories)");
  const fuzz = wide.has("fuzz") ? fuzzCrates : fuzzCrates.filter((f) => has(f) || fuzzTouched.has(f));
  j.fuzz = job(fuzz.length > 0, `targets of ${fuzz.length} crates`, "no fuzzed crate affected (the nightly run fuzzes everything)");

  for (const w of wide) if (j[w] && !j[w].run) j[w] = { run: true, why: "its script or command changed: it runs over every crate" };
  const checkWide = isFull || wide.has("check");
  return {
    full: isFull,
    why: isFull ? (full as string) : [`${direct.size + local.size} crates changed (${local.size} in their tests only), ${affected.size} affected with their dependents`, ...reasons].join("; "),
    crates,
    changed: [...direct, ...local].filter((d) => ws.dirs.has(d)).sort(),
    jobs: j,
    windowsKafka: wk,
    modules,
    fuzz,
    osPkgs,
    checkScope: checkWide ? "all" : nonApp.length ? "crates" : "none",
    check: {
      sim: checkWide || any(["kafka-storage", "kafka-meta"]),
      kafka: checkWide || any(["doze-kafka", "kafka-console", "kafka-server"]),
      codegen: checkWide || models || crates.some((n) => n.startsWith("aws-model-")),
      themes: checkWide || themes || has("doze-app"),
      tools: checkWide || tools,
    },
    unplaced,
    wide: isFull ? Object.keys(j) : [...wide].sort(),
  };
}
