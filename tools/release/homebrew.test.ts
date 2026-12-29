import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { files, goesUp, place } from "./homebrew";

const names = (v: string) => [`doze_${v}_darwin_arm64.tar.gz`, `doze_${v}_linux_amd64.tar.gz`, `doze_${v}_linux_arm64.tar.gz`, `Doze-${v}.dmg`];
const checksums = (v: string, of = names(v)) => of.map((n) => `${String(names(v).indexOf(n) + 1).repeat(64)}  ${n}\n`).join("");
const made = (v: string) => files(v, checksums(v));

describe("what a release gives Homebrew", () => {
  test("a beta: only the names that have betas", () => {
    const got = made("0.4.0-beta.1");
    expect([...got.keys()]).toEqual(["Formula/doze-beta.rb", "Casks/doze-beta.rb"]);
    const [formula, cask] = [...got.values()];
    expect(formula).toContain("class DozeBeta < Formula");
    expect(formula).toContain('version "0.4.0-beta.1"');
    expect(formula).toContain('conflicts_with "doze-dev/tap/doze"');
    expect(formula).toContain(`sha256 "${"1".repeat(64)}"`);
    expect(cask).toContain('cask "doze-beta" do');
    expect(cask).toContain(`sha256 "${"4".repeat(64)}"`);
  });
  test("a final release: both names, so nobody stays on a beta", () => {
    const got = made("0.4.0");
    expect([...got.keys()]).toEqual(["Formula/doze.rb", "Casks/doze.rb", "Formula/doze-beta.rb", "Casks/doze-beta.rb"]);
    expect(got.get("Formula/doze.rb")).toContain("class Doze < Formula");
    expect(got.get("Casks/doze.rb")).toContain('conflicts_with cask: "doze-dev/tap/doze-beta"');
    for (const text of got.values()) {
      expect(text).toContain('version "0.4.0"');
      expect(text).not.toContain("__");
    }
  });
  test("a missing file stops it, but for the Mac's in a dry run", () => {
    const linux = checksums("0.4.0", names("0.4.0").slice(1, 3));
    expect(() => files("0.4.0", linux)).toThrow("checksums.txt has no doze_0.4.0_darwin_arm64.tar.gz");
    expect(files("0.4.0", linux, true).get("Casks/doze.rb")).toContain("0".repeat(64));
    expect(() => files("0.4.0", "", true)).toThrow("linux_amd64");
    expect(() => files("0.4", "")).toThrow("not a version");
  });
});

test("a name in the tap never goes back", () => {
  const has = (v: string) => `class X\n  version "${v}"\n`;
  for (const [v, there, up] of [["0.4.0-beta.2", "0.4.0-beta.1", true], ["0.4.0", "0.4.0-beta.10", true], ["0.4.0-beta.10", "0.4.0-beta.9", true], ["0.4.2", "0.5.0-beta.1", false], ["0.4.0-beta.1", "0.4.0", false], ["0.4.0", "0.4.0", true], ["0.4.0-beta.1", "0.1.1", true]] as const) expect([v, there, goesUp(v, has(there))]).toEqual([v, there, up]);
  expect(goesUp("0.4.0", undefined)).toBe(true);

  const [from, tap] = [0, 1].map(() => mkdtempSync(join(tmpdir(), "tap.")));
  for (const [path, text] of made("0.4.2")) {
    mkdirSync(join(from, path, ".."), { recursive: true });
    writeFileSync(join(from, path), text);
  }
  mkdirSync(join(tap, "Formula"));
  writeFileSync(join(tap, "Formula/doze-beta.rb"), has("0.5.0-beta.1"));
  writeFileSync(join(tap, "Formula/doze.rb"), has("0.1.1"));
  expect(place("0.4.2", from, tap)).toEqual(["Formula/doze-beta.rb stays: the tap has a newer version than 0.4.2", "Formula/doze.rb is 0.4.2", "Casks/doze-beta.rb is 0.4.2", "Casks/doze.rb is 0.4.2"]);
  expect(readFileSync(join(tap, "Formula/doze-beta.rb"), "utf8")).toBe(has("0.5.0-beta.1"));
  expect(readFileSync(join(tap, "Formula/doze.rb"), "utf8")).toContain('version "0.4.2"');
});
