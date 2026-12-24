// The planner's rules, on a small made-up workspace: doze-core under everything; doze-hcl <- doze-config <- doze-cli <- the
// app; doze-names <- doze-cli; doze-desk on core with a dev-dependency on doze-cli; xtask alone. Fuzzed: doze-hcl, doze-config, and
// doze-names, whose fuzz manifest also names doze-hcl (a crate doze-names itself does not reach).
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { type Change, cfgIsTest, decide, JOBS, MAC_CHECKS, OS_PKGS, testOnly } from "./decide";
import { lockChanges, parseLock, workspace } from "./graph";
import { classifyRootManifest, DIFF } from "./plan";

const LOCK = `
version = 4
[[package]]
name = "doze-core"
version = "0.0.0"
dependencies = ["serde"]
[[package]]
name = "doze-hcl"
version = "0.0.0"
dependencies = ["doze-core"]
[[package]]
name = "doze-config"
version = "0.0.0"
dependencies = ["doze-hcl"]
[[package]]
name = "doze-names"
version = "0.0.0"
dependencies = ["doze-core", "bytes"]
[[package]]
name = "doze-cli"
version = "0.0.0"
dependencies = ["doze-config", "doze-names"]
[[package]]
name = "doze-desk"
version = "0.0.0"
dependencies = ["doze-core", "doze-cli"]
[[package]]
name = "doze-app"
version = "0.0.0"
dependencies = ["doze-cli"]
[[package]]
name = "xtask"
version = "0.0.0"
[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aa"
[[package]]
name = "bytes"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bb"
`;
const manifest = (name: string, deps: string[] = [], dev: string[] = []) =>
  `[package]\nname = "${name}"\n[dependencies]\n${deps.map((d) => `${d} = { path = "../${d}" }`).join("\n")}\n[dev-dependencies]\n${dev.map((d) => `${d} = { path = "../${d}" }`).join("\n")}\n`;
const MANIFESTS = new Map([
  ["crates/doze-core", manifest("doze-core")],
  ["crates/doze-hcl", manifest("doze-hcl", ["doze-core"])],
  ["crates/doze-config", manifest("doze-config", ["doze-hcl"])],
  ["crates/doze-names", manifest("doze-names", ["doze-core"])],
  ["crates/doze-cli", manifest("doze-cli", ["doze-config", "doze-names"])],
  ["crates/doze-desk", manifest("doze-desk", ["doze-core"], ["doze-cli"])],
  ["apps/doze-app", manifest("doze-app", ["doze-cli"])],
  ["xtask", manifest("xtask")],
]);
const ws = workspace(parseLock(LOCK), MANIFESTS);
const FUZZ = ["doze-config", "doze-hcl", "doze-names"];
const FUZZ_DEPS = { "doze-config": ["doze-config", "doze-hcl"], "doze-hcl": ["doze-hcl"], "doze-names": ["doze-names", "doze-hcl"] };
const plan = (files: string[], more: Partial<Change> = {}) =>
  decide(ws, FUZZ, { files, lockMembers: new Set(), lockChanged: false, rootManifest: { kind: "none" }, ...more });
const ran = (p: ReturnType<typeof plan>) => Object.entries(p.jobs).filter(([, j]) => j.run).map(([n]) => n).sort();
/** The parts of `cargo xtask mac-check` the plan asks a Mac for. */
const mac = (p: ReturnType<typeof plan>) => MAC_CHECKS.filter((n) => p.mac[n].run);

describe("the graph", () => {
  test("reverse dependencies include dev-dependencies, transitively", () => {
    expect([...(ws.rdeps.get("doze-cli") ?? [])].sort()).toEqual(["doze-app", "doze-desk"]);
  });
  test("the shipped build leaves dev-dependencies out", () => {
    expect([...(ws.builds.get("doze-desk") ?? [])]).toEqual(["doze-core"]);
  });
});

describe("what runs", () => {
  test("docs alone run nothing", () => {
    const p = plan(["docs/port/core/PLAN.md", "README.md"]);
    expect(p.full).toBe(false);
    expect(ran(p)).toEqual([]);
  });

  test("a weight log entry plans as the weight doc does: nothing", () => {
    expect(ran(plan(["docs/port/weight/2026-12-11-gpui-016.md"]))).toEqual(ran(plan(["docs/port/weight.md"])));
    expect(ran(plan(["docs/port/weight/2026-12-11-gpui-016.md"]))).toEqual([]);
  });

  test("a file no rule places runs everything", () => {
    const p = plan(["newthing/x.txt"]);
    expect(p.full).toBe(true);
    expect(p.unplaced).toEqual(["newthing/x.txt"]);
    expect(Object.values(p.jobs).every((j) => j.run)).toBe(true);
    expect(mac(p)).toEqual([...MAC_CHECKS]);
  });

  test("ci.yml runs everything", () => {
    expect(plan([".github/workflows/ci.yml"]).full).toBe(true);
  });

  test("a core source change reaches every dependent", () => {
    const p = plan(["crates/doze-core/src/lib.rs"]);
    expect(p.crates).toEqual(["doze-app", "doze-cli", "doze-config", "doze-core", "doze-desk", "doze-hcl", "doze-names"]);
    expect(p.mac["macos-app"].run).toBe(true);
    expect(p.jobs["weight-doze"].run).toBe(true);
  });

  test("a test-only change retests its crate alone", () => {
    const p = plan(["crates/doze-core/tests/it.rs", "crates/doze-core/src/x/tests.rs"]);
    expect(p.crates).toEqual(["doze-core"]);
    expect(p.jobs["weight-doze"].run).toBe(false);
    expect(mac(p)).toEqual(["macos-check"]);
  });

  test("doze-desk reaches its own tests, not doze-cli's shipped build", () => {
    const p = plan(["crates/doze-desk/src/lib.rs"]);
    expect(p.crates).toEqual(["doze-desk"]);
    expect(p.jobs["weight-doze"].run).toBe(false);
  });

  test("a CI script runs its own jobs over every crate, not everything", () => {
    const p = plan([".github/ci/check.sh"]);
    expect(p.full).toBe(false);
    expect(p.wide).toEqual(["check", "macos-check"]);
    expect(p.jobs.check.run).toBe(true);
    expect(p.check.themes && p.check.tools).toBe(true);
    expect(mac(p)).toEqual(["macos-check"]);
  });

  test("the weight limits run the weight job only", () => {
    expect(ran(plan(["xtask/weight-limits.txt"]))).toEqual(["weight-doze"]);
  });

  test("a third-party package update reaches the members that use it", () => {
    const base = parseLock(LOCK);
    const head = parseLock(LOCK.replace('checksum = "bb"', 'checksum = "bc"'));
    const lc = lockChanges(base, head);
    expect(lc.packages).toEqual(["bytes@1.0.0"]);
    expect([...lc.members].sort()).toEqual(["doze-app", "doze-cli", "doze-desk", "doze-names"]);
    const p = plan(["Cargo.lock"], { lockMembers: lc.members, lockChanged: true });
    expect(p.jobs["supply-chain"].run).toBe(true);
    expect(p.crates).toContain("doze-names");
  });

  test("a crate's testdata reaches doze-config's scan of every testdata folder", () => {
    expect(plan(["crates/doze-names/testdata/x.json"]).crates).toContain("doze-config");
  });

  test("machine scripts and install.sh run nothing", () => {
    const p = plan(["scripts/names-e2e-darwin.sh", "scripts/install.sh"]);
    expect(p.full).toBe(false);
    expect(ran(p)).toEqual([]);
  });

  test("a git hook reaches xtask, whose test runs the hooks' shell test; the notes for agents run nothing", () => {
    const p = plan([".githooks/pre-push", ".githooks/test.sh"]);
    expect(p.full).toBe(false);
    expect(p.unplaced).toEqual([]);
    expect(p.crates).toEqual(["xtask"]);
    expect(ran(p)).toEqual(["check", "windows"]);
    expect(mac(p)).toEqual(["macos-check"]);
    expect(ran(plan(["AGENTS.md", "CLAUDE.md"]))).toEqual([]);
  });
});

// doze-dial (the SDK's connector) as the real lock has it: under doze-fetch, which doze-cli ships, and naming itself, since
// its tests turn its own `ureq` feature on through a dev-dependency on itself.
describe("doze-dial", () => {
  const lock = `
version = 4
[[package]]
name = "doze-dial"
version = "0.0.0"
dependencies = ["doze-dial", "ureq"]
[[package]]
name = "doze-fetch"
version = "0.0.0"
dependencies = ["doze-dial"]
[[package]]
name = "doze-cli"
version = "0.0.0"
dependencies = ["doze-fetch"]
[[package]]
name = "doze-display"
version = "0.0.0"
[[package]]
name = "ureq"
version = "3.5.2"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aa"
`;
  const dial = `[package]\nname = "doze-dial"\n[dependencies]\nureq = { version = "=3.5.2", optional = true }\n[dev-dependencies]\ndoze-dial = { path = ".", features = ["ureq"] }\n`;
  const w = workspace(
    parseLock(lock),
    new Map([
      ["crates/doze-dial", dial],
      ["crates/doze-fetch", manifest("doze-fetch", ["doze-dial"])],
      ["crates/doze-cli", manifest("doze-cli", ["doze-fetch"])],
      ["crates/doze-display", manifest("doze-display")],
    ]),
  );
  const p = (files: string[]) => decide(w, [], { files, lockMembers: new Set(), lockChanged: false, rootManifest: { kind: "none" } });

  test("a change to the race or the connector reaches doze-fetch, doze's weight and the os job on every system", () => {
    for (const f of ["crates/doze-dial/src/race.rs", "crates/doze-dial/src/connect.rs", "crates/doze-dial/Cargo.toml"]) {
      const got = p([f]);
      expect(got.full).toBe(false);
      expect(got.crates).toEqual(["doze-cli", "doze-dial", "doze-fetch"]);
      expect(got.osPkgs).toEqual(["doze-cli", "doze-dial", "doze-fetch"]);
      expect(got.jobs.os.run && got.mac["macos-os"].run && got.jobs.windows.run).toBe(true);
      expect(got.jobs["weight-doze"].run).toBe(true);
    }
    // The pin of ureq is a manifest: its change is a dependency change.
    expect(p(["crates/doze-dial/Cargo.toml"]).jobs["supply-chain"].run).toBe(true);
  });

  test("naming itself as a dev-dependency is not an edge", () => {
    expect([...(w.deps.get("doze-dial") ?? [])]).toEqual([]);
    expect([...(w.rdeps.get("doze-dial") ?? [])].sort()).toEqual(["doze-cli", "doze-fetch"]);
    expect([...(w.builds.get("doze-dial") ?? [])]).toEqual([]);
  });

  test("a move out of doze-fetch counts at the old path too", () => {
    expect(p(["crates/doze-fetch/src/http/eyeballs.rs"]).crates).toEqual(["doze-cli", "doze-fetch"]);
  });
});

describe("the os packages", () => {
  test("are the ones .github/ci/os.sh runs, doze-dial among them (its tests have Windows's and macOS's timings in them)", () => {
    const sh = readFileSync(join(import.meta.dir, "../../.github/ci/os.sh"), "utf8");
    const all = sh.match(/^all=\(([^)]*)\)/m)?.[1].split(/\s+/).filter(Boolean) ?? [];
    expect([...all, "doze-module-derive"].sort()).toEqual([...OS_PKGS].sort());
    expect(all).toContain("doze-dial");
  });
});

describe("the root manifest", () => {
  const base = `[workspace]\nmembers = ["crates/*"]\n[profile.release]\nlto = "fat"\n[profile.release-doze]\ninherits = "release"\nopt-level = "z"\n[profile.release-app]\ninherits = "release"\nopt-level = "z"\n`;
  test("beyond its release profiles it runs everything", () => {
    expect(plan(["Cargo.toml"], { rootManifest: { kind: "other" } }).full).toBe(true);
    expect(classifyRootManifest(base, base.replace('members = ["crates/*"]', 'members = ["crates/*", "xtask"]')).kind).toBe("other");
  });
  test("a [workspace.dependencies] edit runs everything (a feature there changes every user)", () => {
    const a = `${base}[workspace.dependencies]\ntokio = { version = "1", features = ["rt"] }\n`;
    const b = `${base}[workspace.dependencies]\ntokio = { version = "1" }\n`;
    expect(classifyRootManifest(a, b).kind).toBe("other");
  });
  test("each release profile reaches the jobs built in it (and supply-chain, as every Cargo.toml change does), no more", () => {
    const jobs = (p: ReturnType<typeof plan>) => [...mac(p), ...ran(p).filter((n) => n !== "supply-chain")];
    expect(classifyRootManifest(base, base.replace('[profile.release-app]\ninherits = "release"\nopt-level = "z"', '[profile.release-app]\ninherits = "release"\nopt-level = "s"'))).toEqual({ kind: "profile", profiles: ["release-app"] });
    expect(jobs(plan(["Cargo.toml"], { rootManifest: { kind: "profile", profiles: ["release-app"] } }))).toEqual(["macos-app"]);
    expect(jobs(plan(["Cargo.toml"], { rootManifest: { kind: "profile", profiles: ["release-doze"] } }))).toEqual(["weight-doze"]);
    expect(jobs(plan(["Cargo.toml"], { rootManifest: { kind: "profile", profiles: ["release"] } }))).toEqual(["macos-app", "weight-doze"]);
  });
  test("a profile it does not know is not a release profile it can place", () => {
    expect(classifyRootManifest(base, `${base}[profile.release-new]\ninherits = "release"\n`).kind).toBe("other");
  });
});

describe("fuzzing", () => {
  test("a change only inside a fuzz folder runs that crate's fuzzing, and check with no crate", () => {
    const p = plan(["crates/doze-hcl/fuzz/fuzz_targets/parse.rs"]);
    expect(p.fuzz).toEqual(["doze-hcl"]);
    expect(p.crates).toEqual([]);
    expect(p.jobs.check.run).toBe(true);
    expect(p.checkScope).toBe("none");
  });
  test("a crate a fuzz manifest names runs that fuzzing, though the fuzzed crate does not depend on it", () => {
    const p = plan(["crates/doze-hcl/src/lib.rs"], { fuzzDeps: FUZZ_DEPS });
    expect(p.crates).not.toContain("doze-names");
    expect(p.fuzz).toEqual(["doze-config", "doze-hcl", "doze-names"]);
  });
});

describe("renames", () => {
  test("the diff lists a moved file at both paths", () => {
    expect(DIFF).toContain("--no-renames");
  });
});

describe("cfgIsTest", () => {
  for (const [attrs, want] of [
    ["#[cfg(test)]", true],
    ["#[cfg(all(test, unix))]", true],
    ['#[cfg(test)]\n#[path = "x_tests.rs"]', true],
    ['#[cfg(feature = "test-support")]', false],
    ["#[cfg(not(test))]", false],
    ['#[cfg(any(test, feature = "x"))]', false],
    ["", false],
  ] as const)
    test(`${JSON.stringify(attrs)}: ${want}`, () => expect(cfgIsTest(attrs)).toBe(want));
});

describe("testOnly", () => {
  for (const [f, want] of [
    ["crates/a/tests/x.rs", true],
    ["crates/a/benches/b.rs", true],
    ["crates/a/examples/e.rs", true],
    ["crates/a/src/tests.rs", true],
    ["crates/a/src/x/tests.rs", true],
    ["crates/a/src/x/tests/y.rs", true],
    ["crates/a/README.md", true],
    ["crates/a/testdata/go/x.json", true],
    ["crates/a/src/lib.rs", false],
    ["crates/a/src/testing.rs", false],
    ["crates/a/build.rs", false],
    ["crates/a/Cargo.toml", false],
  ] as const)
    test(`${f}: ${want}`, () => expect(testOnly("crates/a", f)).toBe(want));
});

describe("macOS: checked on a Mac, never in CI", () => {
  test("no macOS part is a job of the plan, whatever changed", () => {
    for (const p of [plan(["apps/doze-app/src/main.rs"]), plan([".github/workflows/ci.yml"]), plan([], { full: "the nightly run" })]) expect(Object.keys(p.jobs).sort()).toEqual([...JOBS].sort());
  });
  test("the app and a crate under it ask for every part; Linux and Windows run as they did", () => {
    const p = plan(["apps/doze-app/src/main.rs", "crates/doze-names/src/lib.rs"]);
    expect(mac(p)).toEqual([...MAC_CHECKS]);
    expect(p.jobs.check.run && p.jobs.os.run && p.jobs.modules.run && p.jobs.windows.run).toBe(true);
  });
  test("only what the change reaches is asked for: nothing for docs", () => {
    expect(mac(plan(["docs/port/core/PLAN.md"]))).toEqual([]);
    expect(mac(plan(["xtask/weight-limits.txt"]))).toEqual([]);
    expect(mac(plan(["apps/doze-app/bundle/Info.plist"]))).toEqual(["macos-app"]);
  });
  test("each part is asked for by the names the jobs were narrowed to, and whole when they are all of them", () => {
    // Its crate and the crates that depend on it (here: no module). The app is one program and carries the CLI, so it is whole.
    const cli = plan(["crates/doze-cli/src/main.rs"]);
    expect(cli.macWords).toEqual(["macos-app", "macos-check:doze-cli", "macos-check:doze-desk", "macos-os:doze-desk", "macos-os:doze-cli"]);
    // The app's sources retest doze-desk (it reads them), and nothing else under it.
    expect(plan(["apps/doze-app/src/main.rs"]).macWords).toEqual(["macos-app", "macos-check:doze-desk", "macos-os:doze-desk"]);
    const names = plan(["crates/doze-names/tests/dns.rs"]);
    expect(names.macWords).toEqual(["macos-check:doze-names", "macos-os:doze-names", "macos-modules:names"]);
    expect(plan(["docs/port/core/PLAN.md"]).macWords).toEqual([]);
    for (const f of ["newthing/x.txt", "xtask/src/mac_check.rs", "xtask/src/mac_parts.rs"]) expect(plan([f]).macWords).toEqual([...MAC_CHECKS]);
    // A script of the part's own runs it whole, and the others stay out.
    expect(plan([".github/ci/os.sh"]).macWords).toEqual(["macos-os"]);
    expect(plan([".github/ci/modules.sh"]).macWords).toEqual(["macos-modules"]);
  });
  test("mac-check's own files ask for the parts they run, and place", () => {
    const app = plan(["tools/mac-check/app.sh"]);
    expect(app.full).toBe(false);
    expect(ran(app)).toEqual([]);
    expect(mac(app)).toEqual(["macos-app"]);
    expect(mac(plan(["xtask/src/mac_check.rs"]))).toEqual([...MAC_CHECKS]);
  });
});

describe("ci.yml", () => {
  type Job = { if?: string; needs?: string | string[]; outputs?: Record<string, string>; "runs-on": string; strategy?: unknown };
  const yml = Bun.YAML.parse(readFileSync(join(import.meta.dir, "../../.github/workflows/ci.yml"), "utf8")) as { jobs: Record<string, Job> };
  test("no job runs on macOS", () => {
    for (const [name, j] of Object.entries(yml.jobs)) expect(`${name} ${JSON.stringify([j["runs-on"], j.strategy])}`).not.toMatch(/macos|darwin/i);
  });
  test("every planned job asks the plan, all-green waits for it, and no job runs outside the plan", () => {
    for (const j of JOBS) {
      const key = `run_${j.replaceAll("-", "_")}`;
      expect(yml.jobs[j].if).toStartWith(`needs.plan.outputs.${key} == 'true'`);
      expect(Object.keys(yml.jobs.plan.outputs ?? {})).toContain(key);
    }
    expect(Object.keys(yml.jobs).sort()).toEqual([...JOBS, "gate", "plan", "all-green", "nightly-report"].sort());
    expect([...(yml.jobs["all-green"].needs as string[])].sort()).toEqual([...JOBS, "gate", "plan"].sort());
  });
});

describe("the plan CI passes on", () => {
  test("a change that deletes thousands of files stays small enough for an environment variable", async () => {
    const { compact } = await import("./plan");
    const files = Array.from({ length: 9000 }, (_, i) => `gone/folder/file-${i}.txt`);
    const p = compact(plan(files));
    expect(p.unplaced.length).toBe(20);
    expect(p.unplacedCount).toBe(9000);
    expect(JSON.stringify(p).length).toBeLessThan(64 * 1024);
  });
});
