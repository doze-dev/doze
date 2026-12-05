// The planner's rules, on a small made-up workspace: core <- kafka-wire <- doze-kafka, core <- aws-core <- doze-aws, an app
// on core, doze-cli on core, and kafka-console with a dev-dependency on doze-cli.
import { describe, expect, test } from "bun:test";
import { type Change, decide, testOnly } from "./decide";
import { lockChanges, parseLock, workspace } from "./graph";

const LOCK = `
version = 4
[[package]]
name = "doze-core"
version = "0.0.0"
dependencies = ["serde"]
[[package]]
name = "kafka-wire"
version = "0.0.0"
dependencies = ["doze-core", "bytes"]
[[package]]
name = "kafka-console"
version = "0.0.0"
dependencies = ["kafka-wire", "doze-cli"]
[[package]]
name = "doze-kafka"
version = "0.0.0"
dependencies = ["kafka-wire", "kafka-console"]
[[package]]
name = "aws-core"
version = "0.0.0"
dependencies = ["doze-core"]
[[package]]
name = "doze-aws"
version = "0.0.0"
dependencies = ["aws-core"]
[[package]]
name = "doze-cli"
version = "0.0.0"
dependencies = ["doze-core"]
[[package]]
name = "doze-app"
version = "0.0.0"
dependencies = ["doze-cli"]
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
  ["crates/kafka-wire", manifest("kafka-wire", ["doze-core"])],
  ["crates/kafka-console", manifest("kafka-console", ["kafka-wire"], ["doze-cli"])],
  ["crates/doze-kafka", manifest("doze-kafka", ["kafka-wire", "kafka-console"])],
  ["crates/aws-core", manifest("aws-core", ["doze-core"])],
  ["crates/doze-aws", manifest("doze-aws", ["aws-core"])],
  ["crates/doze-cli", manifest("doze-cli", ["doze-core"])],
  ["apps/doze-app", manifest("doze-app", ["doze-cli"])],
]);
const ws = workspace(parseLock(LOCK), MANIFESTS);
const plan = (files: string[], more: Partial<Change> = {}) =>
  decide(ws, ["kafka-wire", "doze-cli"], { files, lockMembers: new Set(), lockChanged: false, rootManifest: { kind: "none" }, ...more });
const ran = (p: ReturnType<typeof plan>) => Object.entries(p.jobs).filter(([, j]) => j.run).map(([n]) => n).sort();

describe("the graph", () => {
  test("reverse dependencies include dev-dependencies, transitively", () => {
    expect([...(ws.rdeps.get("doze-cli") ?? [])].sort()).toEqual(["doze-app", "doze-kafka", "kafka-console"]);
  });
  test("the shipped build leaves dev-dependencies out", () => {
    expect([...(ws.builds.get("kafka-console") ?? [])]).toEqual(["kafka-wire"]);
  });
});

describe("what runs", () => {
  test("docs alone run nothing", () => {
    const p = plan(["docs/kafka/lab.md", "README.md"]);
    expect(p.full).toBe(false);
    expect(ran(p)).toEqual([]);
  });

  test("a file no rule places runs everything", () => {
    const p = plan(["newthing/x.txt"]);
    expect(p.full).toBe(true);
    expect(p.unplaced).toEqual(["newthing/x.txt"]);
    expect(Object.values(p.jobs).every((j) => j.run)).toBe(true);
  });

  test("ci.yml runs everything", () => {
    expect(plan([".github/workflows/ci.yml"]).full).toBe(true);
  });

  test("a core source change reaches every dependent", () => {
    const p = plan(["crates/doze-core/src/lib.rs"]);
    expect(p.crates).toEqual(["aws-core", "doze-app", "doze-aws", "doze-cli", "doze-core", "doze-kafka", "kafka-console", "kafka-wire"]);
    expect(p.jobs["macos-app"].run).toBe(true);
    expect(p.jobs["weight-kafka"].run).toBe(true);
  });

  test("a test-only change retests its crate alone", () => {
    const p = plan(["crates/doze-core/tests/it.rs", "crates/doze-core/src/x/tests.rs"]);
    expect(p.crates).toEqual(["doze-core"]);
    expect(p.jobs["weight-kafka"].run).toBe(false);
    expect(p.jobs["macos-app"].run).toBe(false);
  });

  test("doze-cli reaches kafka-console's tests but not doze-kafka's shipped build", () => {
    const p = plan(["crates/doze-cli/src/lib.rs"]);
    expect(p.crates).toContain("kafka-console");
    expect(p.jobs["weight-doze"].run).toBe(true);
    expect(p.jobs["weight-kafka"].run).toBe(false);
  });

  test("a kafka change runs the kafka jobs, not the app, aws or the browser tests", () => {
    const p = plan(["crates/kafka-wire/src/lib.rs"]);
    expect(p.crates).toEqual(["doze-kafka", "kafka-console", "kafka-wire"]);
    expect(p.jobs["macos-app"].run).toBe(false);
    expect(p.jobs["weight-aws"].run).toBe(false);
    expect(p.jobs["console-e2e"].run).toBe(false);
    expect(p.jobs["weight-kafka"].run).toBe(true);
    expect(p.fuzz).toEqual(["kafka-wire"]);
  });

  test("web/ reaches kafka-console and the web job", () => {
    const p = plan(["web/src/pages/lab/rule-sheet.tsx"]);
    expect(p.jobs.web.run).toBe(true);
    expect(p.crates).toEqual(["doze-kafka", "kafka-console"]);
    expect(p.jobs["console-check"].run).toBe(false);
  });

  test("an aws crate runs the browser tests; core alone does not", () => {
    expect(plan(["crates/aws-core/src/lib.rs"]).jobs["console-e2e"].run).toBe(true);
    expect(plan(["crates/doze-core/src/lib.rs"]).jobs["console-e2e"].run).toBe(false);
  });

  test("a fuzz target's change runs that crate's fuzzing, not its tests", () => {
    const p = plan(["crates/kafka-wire/fuzz/fuzz_targets/frame.rs"]);
    expect(p.fuzz).toEqual(["kafka-wire"]);
    expect(p.crates).toEqual([]);
  });

  test("a CI script runs its own jobs over every crate, not everything", () => {
    const p = plan([".github/ci/check.sh"]);
    expect(p.full).toBe(false);
    expect(p.wide).toEqual(["check", "macos-check"]);
    expect(p.jobs.check.run).toBe(true);
    expect(p.check.sim && p.check.codegen).toBe(true);
    expect(p.jobs["macos-app"].run).toBe(false);
  });

  test("the weight limits run the weight jobs only", () => {
    const p = plan(["xtask/weight-limits.txt"]);
    expect(ran(p)).toEqual(["weight-aws", "weight-doze", "weight-kafka"]);
  });

  test("a third-party package update reaches the members that use it", () => {
    const base = parseLock(LOCK);
    const head = parseLock(LOCK.replace('checksum = "bb"', 'checksum = "bc"'));
    const lc = lockChanges(base, head);
    expect(lc.packages).toEqual(["bytes@1.0.0"]);
    expect([...lc.members].sort()).toEqual(["doze-kafka", "kafka-console", "kafka-wire"]);
    const p = plan(["Cargo.lock"], { lockMembers: lc.members, lockChanged: true });
    expect(p.jobs["supply-chain"].run).toBe(true);
    expect(p.jobs["macos-app"].run).toBe(false);
  });

  test("the root manifest beyond dependencies and release profiles runs everything", () => {
    expect(plan(["Cargo.toml"], { rootManifest: { kind: "other" } }).full).toBe(true);
    expect(plan(["Cargo.toml"], { rootManifest: { kind: "profile" } }).jobs["weight-kafka"].run).toBe(true);
  });

  test("a crate's testdata reaches doze-config's scan of every testdata folder (when it exists)", () => {
    // doze-config is not in this small workspace: the rule names a member that is absent, and nothing breaks.
    expect(plan(["crates/kafka-wire/testdata/x.json"]).crates).toEqual(["kafka-wire"]);
  });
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
