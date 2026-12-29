// What is this repository's own: its recipe, and that release.yml publishes nothing the check did not pass.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { engineRefusal, recipe } from "./recipe";

const root = resolve(import.meta.dir, "../..");

test("the tags it releases, betas too, and the files each has", () => {
  expect(recipe.version("v0.3.0")).toBe("0.3.0");
  expect(recipe.version("v0.4.0-beta.1")).toBe("0.4.0-beta.1");
  for (const t of ["module/aws/v0.3.0", "sdk-v0.2.0", "v0.3", "v0.3.0-rc1", "v0.4.0-beta", "xv0.3.0", "0.3.0"]) expect(recipe.version(t)).toBeUndefined();
  expect(recipe.files("0.4.0-beta.1")).toEqual(["doze_0.4.0-beta.1_darwin_arm64.tar.gz", "Doze.app.zip", "Doze-0.4.0-beta.1.dmg"]);
  for (const v of ["0.3.0", "0.4.0-beta.1"]) expect(recipe.version(recipe.tag(v))).toBe(v);
  // GitHub changes any other character in the name of an uploaded file, and publish.ts would not find it again.
  for (const f of recipe.files("0.4.0-beta.1")) expect(f).toMatch(/^[\w.-]+$/);
});

test("a signed app takes only an engine of its own team; an ad hoc one takes any, of one signer", () => {
  const [A, B] = ["AAAAAAAAAA", "BBBBBBBBBB"];
  for (const [teams, team] of [[[A, A], A], [[A, A], undefined], [[undefined, undefined], undefined]] as const) expect(engineRefusal([...teams], team, "1.2.3")).toBeUndefined();
  expect(engineRefusal([undefined, undefined], A, "1.2.3")).toContain("is signed ad hoc, and this release by team AAAAAAAAAA");
  expect(engineRefusal([B, B], A, "1.2.3")).toContain("Move the pin");
  expect(engineRefusal([A, undefined], undefined, "1.2.3")).toContain("not signed by one signer");
});

describe("release.yml", () => {
  type Step = { name?: string; if?: string; run?: string; with?: Record<string, unknown> };
  type Job = { "runs-on": string; needs?: string | string[]; if?: string; permissions?: Record<string, string>; strategy?: { matrix: { include: { os: string }[] } }; steps: Step[] };
  const jobs = (Bun.YAML.parse(readFileSync(join(root, ".github/workflows", recipe.workflow), "utf8")) as { jobs: Record<string, Job> }).jobs;
  const needs = (j: string): string[] => [jobs[j].needs ?? []].flat();
  const before = (j: string): Set<string> => new Set(needs(j).flatMap((n) => [n, ...before(n)]));
  const runs = (j: string) => jobs[j].steps.map((s) => s.run ?? "").join("\n");

  test("asks for no Mac runner, and knows no secret but the tap's", () => {
    const machines = Object.values(jobs).flatMap((j) => [j["runs-on"], ...(j.strategy?.matrix.include.map((i) => i.os) ?? [])]);
    expect(machines.filter((m) => /macos/.test(m))).toEqual([]);
    const text = readFileSync(join(root, ".github/workflows", recipe.workflow), "utf8");
    expect(new Set([...text.matchAll(/secrets\.(\w+)/g)].map((m) => m[1]))).toEqual(new Set(["HOMEBREW_TAP_TOKEN"]));
  });
  test("checks the Mac's files in a real run, and everything public comes after", () => {
    expect(runs("mac-files")).toContain("tools/release-mac/check.ts");
    expect(jobs["mac-files"].if).toBe("needs.plan.outputs.dry_run != 'true'");
    for (const j of ["assemble", "publish", "tap"]) expect([...before(j)]).toContain("mac-files");
    for (const j of ["publish", "tap"]) expect(jobs[j].if).toBe("needs.plan.outputs.dry_run != 'true'");
  });
  test("goes on without them only in a dry run", () => {
    expect(jobs.assemble.if).toContain("needs.mac-files.result == 'success' || (needs.plan.outputs.dry_run == 'true' && needs.mac-files.result == 'skipped')");
  });
  test("only the check and the publishing may write, and only publish.ts publishes", () => {
    expect(Object.keys(jobs).filter((j) => jobs[j].permissions?.contents === "write").sort()).toEqual(["mac-files", "publish"]);
    expect(runs("publish")).toContain("tools/release-mac/publish.ts release");
    for (const j of Object.keys(jobs)) expect(runs(j)).not.toMatch(/gh release (create|upload|edit)/);
  });
  test("where the Mac built it, and the signature, are among the release's files", () => {
    expect(runs("assemble")).toContain("-name 'mac-build.json*'");
  });
});
