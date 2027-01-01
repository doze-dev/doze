import { expect, test } from "bun:test";
import { join } from "node:path";
import { version } from "./version";

test("a release's version is X.Y.Z, or X.Y.Z-beta.N for a beta", () => {
  for (const [text, beta] of [["0.4.0", false], ["10.20.30", false], ["0.4.0-beta.1", true], ["0.4.0-beta.12", true]] as const) expect(version(text)).toEqual({ full: text, beta });
  for (const text of ["", "v0.4.0", "0.4", "0.4.0.1", "0.04.0", "0.4.0-beta", "0.4.0-beta.0", "0.4.0-beta.01", "0.4.0-beta1", "0.4.0-rc.1", "0.4.0~beta.1", "0.4.0-beta.1.2", "0.4.0\n", "0.4.0; echo"]) expect(version(text)).toBeUndefined();
});

test("the workflow is told in two lines, or the job fails", () => {
  const said = (text: string) => Bun.spawnSync(["bun", join(import.meta.dir, "version.ts"), text]);
  expect(said("0.4.0-beta.1").stdout.toString()).toBe("version=0.4.0-beta.1\nbeta=true\n");
  expect(said("0.4.0").stdout.toString()).toBe("version=0.4.0\nbeta=false\n");
  expect(said("0.4").exitCode).toBe(1);
});
