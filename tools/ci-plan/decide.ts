// From what changed to what CI runs: pure, so the tests and the replay of old pull requests can call it with made-up or
// historical input.
import { closure, type Workspace } from "./graph";
import { DENY, EVERYTHING, EXTRA, INERT, SCOPED, WEIGHT_LIMITS } from "./rules";

export type Change = {
  files: string[];
  /** Members whose third-party dependencies changed in Cargo.lock. */
  lockMembers: Set<string>;
  lockChanged: boolean;
  /** The root Cargo.toml: `none`, `profile` (only release profiles changed, named: release, release-doze, release-app) or
   * `other` (anything else: members, lints, patches, [workspace.dependencies], the dev or test profile…). */
  rootManifest: { kind: "none" | "profile" | "other"; profiles?: string[] };
  /** Each fuzz crate's members, as its own fuzz/Cargo.toml names them by path (a fuzz workspace may depend on crates
   * that do not depend on it: aws-schema's fuzzer used aws-model crates). */
  fuzzDeps?: Record<string, string[]>;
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
  /** Module-acceptance parts to run (valkey, kvrocks, temporal, mariadb, ferret, postgres, names, hcl). */
  modules: string[];
  /** Fuzz crates (crates/<name>/fuzz) whose targets run. */
  fuzz: string[];
  /** The os script's packages to run. */
  osPkgs: string[];
  /** What check lints and tests: every crate, the affected ones, or no Rust at all. */
  checkScope: "all" | "crates" | "none";
  /** Steps of check.sh beyond the per-crate ones. */
  check: { themes: boolean; tools: boolean };
  /** Files no rule placed (each one made the run full). */
  unplaced: string[];
  /** Jobs that run over every crate whatever the crates say (a change to their own script or command). */
  wide: string[];
  /** The parts of `cargo xtask mac-check` this change could make fail. No CI job runs them, so they are not in `jobs`:
   * when any of them runs, `.githooks/pre-push` asks for a Mac's stamp (`plan.ts --mac-checks`). */
  mac: Record<MacCheck, JobPlan>;
  /** Those parts in words, narrowed to what the change reaches (macWords). */
  macWords: string[];
};

/** What only a Mac can check, by part. CI has no macOS job (owner 2026-12-24: GitHub rarely has a Mac runner free);
 * these were four of its jobs, and `cargo xtask mac-check` runs all of them (xtask/src/mac_check.rs, held to this
 * list by its test). */
export const MAC_CHECKS = ["macos-app", "macos-check", "macos-os", "macos-modules"] as const;
export type MacCheck = (typeof MAC_CHECKS)[number];

/** What `cargo xtask mac-check` is asked to run (`plan.ts --mac-checks`), as words: `macos-check` is that part whole,
 * `macos-check:doze-cli` that part for one name. A Mac's stamp holds the same words, and `.githooks/pre-push` wants every
 * one of them. A list that is all of a part's names is the part whole. The names narrow the scripts as CI's plan narrowed
 * the jobs: macos-check to the affected crates, macos-os to its affected packages, macos-modules to the affected modules.
 * macos-app is one program, so it is always whole. */
function macWords(mac: Record<MacCheck, JobPlan>, crates: string[] | "all", osPkgs: string[], modules: string[]): string[] {
  const names: Record<MacCheck, string[] | "all"> = {
    "macos-app": "all",
    "macos-check": crates,
    "macos-os": osPkgs.length === OS_PKGS.length ? "all" : osPkgs,
    "macos-modules": modules.length === Object.keys(MODULE_PARTS).length ? "all" : modules,
  };
  return MAC_CHECKS.filter((n) => mac[n].run).flatMap((n) => {
    const of = names[n];
    return of === "all" ? [n] : of.map((name) => `${n}:${name}`);
  });
}

/** The jobs of ci.yml the plan decides. `gate`, `plan`, `all-green` and `nightly-report` are not planned. */
export const JOBS = ["check", "windows", "os", "modules", "weight-doze", "supply-chain", "fuzz"] as const;

/** doze-os and the module protocol: .github/ci/os.sh's packages. */
export const OS_PKGS = ["doze-os", "doze-module-proto", "doze-module", "doze-module-host", "doze-module-test", "doze-module-release", "doze-resp", "doze-module-valkey", "doze-module-kvrocks", "doze-module-temporal", "doze-module-mariadb", "doze-names", "doze-control", "doze-projects", "doze-journal", "doze-display", "doze-desk", "doze-cli", "doze-doctor", "doze-logstore", "doze-bind", "doze-dial", "doze-fetch", "doze-detect", "doze-hcl", "doze-config", "doze-engine", "doze-daemon", "doze-module-derive"];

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
};

/** The binaries the weight jobs build, by job. */
export const WEIGHED = { "weight-doze": "doze-cli" } as const;

/** Which jobs (and parts of mac-check) build in each release profile (a profile inherits `release`, so a change there reaches them all). */
export const PROFILE_JOBS: Record<string, string[]> = {
  release: ["weight-doze", "macos-app"],
  "release-doze": ["weight-doze"],
  "release-app": ["macos-app"],
};

/** A file that only its own crate's tests compile: an integration test, bench, example or test data, a `#[cfg(test)]` module
 * (`src/**\/tests.rs` or `src/**\/tests/`; `bun tools/ci-plan/guard.ts` holds every one of those to `#[cfg(test)]`), or
 * a crate's own notes. A change there retests the crate, not the crates that depend on it. */
export function testOnly(dir: string, file: string): boolean {
  const rel = file.slice(dir.length + 1);
  return /^(tests|benches|examples|testdata)\//.test(rel) || /^src\/(.+\/)?tests(\.rs|\/)/.test(rel) || /\.md$/.test(rel);
}

/** Whether a module's attributes compile it only for tests: `#[cfg(test)]` or `#[cfg(all(test, …))]`. Anything else
 * (`cfg(feature = "test-support")`, `cfg(not(test))`, `cfg(any(test, …))`) can reach other crates, so a change there is
 * not test-only (guard.ts holds every tests module to this). */
export function cfgIsTest(attrs: string): boolean {
  return [...attrs.matchAll(/#\[cfg\(([^\]]*)\)\]/g)].some((m) => /^\s*test\s*$/.test(m[1]) || /^\s*all\(\s*test\s*(,|\))/.test(m[1]));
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
  /** Jobs and parts of mac-check a changed file makes run over every crate (SCOPED). */
  const wide = new Set<string>();
  const unplaced: string[] = [];
  const reasons: string[] = [];
  let full = c.full;
  let tools = false;
  let weightLimits = false;
  let deny = false;
  let themes = false;
  const fuzzTouched = new Set<string>();
  for (const f of c.files) {
    const extra = EXTRA.filter((e) => e.path.test(f));
    for (const e of extra) for (const m of e.members) direct.add(m);
    if (/^tools\/(machine-test|route-diag|reach)\//.test(f)) tools = true;
    if (/^apps\/doze-app\/themes\//.test(f)) themes = true;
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
  if (c.rootManifest.kind === "other") full ??= "the root Cargo.toml changed beyond its release profiles";
  for (const m of c.lockMembers) direct.add(m);
  // A release profile reaches the jobs that build in it, and nothing else (no crate changed).
  const profileJobs = new Set((c.rootManifest.kind === "profile" ? (c.rootManifest.profiles ?? []) : []).flatMap((p) => PROFILE_JOBS[p] ?? []));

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
  const rust = isFull || affected.size > 0;
  const nonApp = crates.filter((n) => n !== "doze-app");
  const job = (run: boolean, why: string, whyNot: string): JobPlan => ({ run, why: run ? why : whyNot });
  const j: Record<string, JobPlan> = {};
  const mac = {} as Record<MacCheck, JobPlan>;

  if (c.lockChanged) reasons.push("Cargo.lock changed");
  // A change only inside a fuzz folder still runs check, with no crate: its lint-size and fuzz-check read fuzz targets.
  const fuzzOnly = fuzzTouched.size > 0;
  j.check = job(rust || tools || fuzzOnly, isFull ? "everything" : rust ? `${nonApp.length} crates affected` : tools ? "the bun tools changed" : "a fuzz target changed (lint-size, fuzz-check)", "no Rust or checked tool changed");
  j.windows = job(nonApp.length > 0, `${nonApp.length} crates affected`, "no crate affected");
  const osPkgs = wide.has("os") || wide.has("macos-os") ? OS_PKGS : OS_PKGS.filter(has);
  j.os = job(osPkgs.length > 0, `${osPkgs.length} of the os packages affected`, "no os package affected");
  const modules = (wide.has("modules") || wide.has("macos-modules") ? Object.keys(MODULE_PARTS) : Object.entries(MODULE_PARTS).filter(([, m]) => has(m)).map(([p]) => p));
  j.modules = job(modules.length > 0, `acceptance of ${modules.join(", ")}`, "no module affected");
  mac["macos-app"] = job(has("doze-app") || themes || profileJobs.has("macos-app"), profileJobs.has("macos-app") && !has("doze-app") ? "a release profile the app is built in changed" : "the app or a crate it uses changed", "the app is not affected");
  mac["macos-check"] = job(nonApp.length > 0, `${nonApp.length} crates affected`, "no crate affected");
  mac["macos-os"] = job(osPkgs.length > 0, "os packages affected", "no os package affected");
  mac["macos-modules"] = job(modules.length > 0, `acceptance of ${modules.join(", ")}`, "no module affected");
  for (const [name, bin] of Object.entries(WEIGHED)) {
    // What the binary is built from: its normal and build dependencies only. A test-only change never reaches it.
    const tree = new Set([bin, ...closure(ws, bin, "builds")]);
    const inTree = [...tree].some((d) => direct.has(d));
    j[name] = job(isFull || inTree || weightLimits || profileJobs.has(name), `${bin}'s shipped build changed`, `nothing ${bin} is built from changed`);
  }
  j["supply-chain"] = job(isFull || c.lockChanged || deny || c.files.some((f) => f.endsWith("Cargo.toml")), "dependencies or deny.toml changed", "no dependency changed (the nightly run checks new advisories)");
  // A fuzz crate runs when it, a crate its own fuzz manifest names, or its fuzz folder changed.
  const fuzz = wide.has("fuzz") ? fuzzCrates : fuzzCrates.filter((f) => has(f) || fuzzTouched.has(f) || (c.fuzzDeps?.[f] ?? []).some(has));
  j.fuzz = job(fuzz.length > 0, `targets of ${fuzz.length} crates`, "no fuzzed crate affected (the nightly run fuzzes everything)");

  for (const plans of [j, mac] as Record<string, JobPlan>[])
    for (const w of wide) if (plans[w] && !plans[w].run) plans[w] = { run: true, why: "its script or command changed: it runs over every crate" };
  const checkWide = isFull || wide.has("check");
  return {
    full: isFull,
    why: isFull ? (full as string) : [`${direct.size + local.size} crates changed (${local.size} in their tests only), ${affected.size} affected with their dependents`, ...reasons].join("; "),
    crates,
    changed: [...direct, ...local].filter((d) => ws.dirs.has(d)).sort(),
    jobs: j,
    modules,
    fuzz,
    osPkgs,
    checkScope: checkWide ? "all" : nonApp.length ? "crates" : "none",
    check: {
      themes: checkWide || themes || has("doze-app"),
      tools: checkWide || tools,
    },
    unplaced,
    wide: isFull ? [...JOBS, ...MAC_CHECKS] : [...wide].sort(),
    mac,
    macWords: macWords(mac, checkWide || wide.has("macos-check") ? "all" : nonApp, osPkgs, modules),
  };
}
