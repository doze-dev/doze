// What is this repository's own: its recipe, and that release.yml publishes nothing the check did not pass.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { recipe } from "./recipe";

const root = resolve(import.meta.dir, "../..");

test("the tags it releases, and the files each has", () => {
  expect(recipe.version("v0.3.0")).toBe("0.3.0");
  for (const t of ["module/aws/v0.3.0", "sdk-v0.2.0", "v0.3", "v0.3.0-rc1", "xv0.3.0"]) expect(recipe.version(t)).toBeUndefined();
  expect(recipe.files("0.3.0")).toEqual(["doze_0.3.0_darwin_arm64.tar.gz", "doze-darwin_arm64"]);
  expect(recipe.version(recipe.tag("0.3.0"))).toBe("0.3.0");
});

describe("release.yml", () => {
  type Step = { name?: string; if?: string; run?: string; with?: Record<string, unknown> };
  type Job = { "runs-on": string; needs?: string | string[]; if?: string; permissions?: Record<string, string>; strategy?: { matrix: { include: { os: string }[] } }; steps: Step[] };
  const jobs = (Bun.YAML.parse(readFileSync(join(root, ".github/workflows", recipe.workflow), "utf8")) as { jobs: Record<string, Job> }).jobs;
  const needs = (j: string): string[] => [jobs[j].needs ?? []].flat();
  const before = (j: string): Set<string> => new Set(needs(j).flatMap((n) => [n, ...before(n)]));
  const runs = (j: string) => jobs[j].steps.map((s) => s.run ?? "").join("\n");

  test("asks for a Mac runner for Doze.app only, and for the CLI in a dry run", () => {
    const macs = Object.keys(jobs).filter((j) => /macos/.test([jobs[j]["runs-on"], ...(jobs[j].strategy?.matrix.include.map((i) => i.os) ?? [])].join(" ")));
    expect(macs.sort()).toEqual(["app-macos", "cli-macos"]);
    expect(jobs["cli-macos"]["runs-on"]).toBe("${{ needs.plan.outputs.dry_run == 'true' && 'macos-latest' || 'ubuntu-24.04' }}");
  });
  test("a real run checks the Mac's files and builds none; a dry run builds and checks none", () => {
    const steps = jobs["cli-macos"].steps;
    expect(steps.find((s) => s.run?.includes("tools/release-mac/check.ts"))?.if).toBe("env.DRY_RUN != 'true'");
    expect(steps.filter((s) => s.run?.includes("cargo")).map((s) => s.if)).toEqual(["env.DRY_RUN == 'true'"]);
  });
  test("the app, the checksums and everything public come after them", () => {
    for (const j of ["app-macos", "assemble", "publish", "tap"]) expect([...before(j)]).toContain("cli-macos");
    for (const j of ["publish", "tap"]) expect(jobs[j].if).toBe("needs.plan.outputs.dry_run != 'true'");
  });
  test("only the check and the publishing may write, and only publish.ts publishes", () => {
    expect(Object.keys(jobs).filter((j) => jobs[j].permissions?.contents === "write").sort()).toEqual(["cli-macos", "publish"]);
    expect(runs("publish")).toContain("tools/release-mac/publish.ts release");
    for (const j of Object.keys(jobs)) expect(runs(j)).not.toMatch(/gh release (create|upload|edit)/);
  });
  test("where the Mac built it, and the signature, are among the release's files", () => {
    expect(runs("assemble")).toContain("-name 'mac-build.json*'");
  });
});
