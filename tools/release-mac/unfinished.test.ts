// A signed build that stopped: what of it the next run uses again, and whose it must be.
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { signer } from "./apple";
import { FakeApple, SHA1, TEAM, temp } from "./fake";
import { forget, keep, newWork, remembering, resume } from "./unfinished";

const was = process.env.TMPDIR;
beforeAll(() => void (process.env.TMPDIR = temp()));
// Assigned, `undefined` would be a folder of that name for every test after these: Linux has no TMPDIR by itself.
afterAll(() => {
  if (was === undefined) delete process.env.TMPDIR;
  else process.env.TMPDIR = was;
});

/** A build's folder with a clone in it, and one program signed. */
function stopped(apple = new FakeApple()) {
  const work = mkdtempSync(newWork());
  const src = join(work, "src");
  mkdirSync(src);
  const git = (...a: string[]) => Bun.spawnSync(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-C", src, ...a]).stdout.toString().trim();
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "-m", "one");
  for (const d of ["cargo", "home", "files", "tar"]) mkdirSync(join(work, d));
  const sign = (bytes: string) => {
    const path = join(work, "files", "tool");
    writeFileSync(path, bytes);
    remembering(apple.run, signer(apple.run, { sha1: SHA1, team: TEAM }), work).sign(path, "dev.doze.tool");
    return readFileSync(path, "utf8");
  };
  return { apple, work, src, sign, out: join(temp(), "release-mac/v1"), whose: { tag: "v1", commit: git("rev-parse", "HEAD"), team: TEAM } };
}
const signatures = (apple: FakeApple) => apple.asked("codesign").filter((c) => c.includes("--sign")).length;

describe("a build that stopped after a program was signed", () => {
  test("is gone on with: the clone, cargo's folders and the signature stay, the rest is made again", () => {
    const s = stopped();
    const first = s.sign("a tool");
    expect(keep(s.out, s.work, s.whose)).toBe(true);
    expect(resume(s.out, s.whose)).toBe(s.work);
    expect(readdirSync(s.work).sort()).toEqual(["cargo", "home", "signatures", "src"]);
    mkdirSync(join(s.work, "files"));
    expect(s.sign("a tool")).toBe(first);
    expect(signatures(s.apple)).toBe(1);
    // Another program under the same name is another's signature.
    expect(s.sign("another tool")).toContain("another tool");
    expect(signatures(s.apple)).toBe(2);
  });
  test("is not kept when nothing was signed yet", () => {
    const s = stopped();
    expect(keep(s.out, s.work, s.whose)).toBe(false);
    expect(resume(s.out, s.whose)).toBeUndefined();
  });
  test("is taken away for another tag, commit or team, and when its source was changed", () => {
    for (const other of [{ tag: "v2" }, { commit: "0".repeat(40) }, { team: "ZZZZZ99999" }, {}]) {
      const s = stopped();
      s.sign("a tool");
      keep(s.out, s.work, s.whose);
      if (!Object.keys(other).length) writeFileSync(join(s.src, "stray"), "x");
      expect(resume(s.out, { ...s.whose, ...other })).toBeUndefined();
      expect([existsSync(s.work), existsSync(`${s.out}.unfinished.json`)]).toEqual([false, false]);
    }
  });
  test("a note that names a folder of somebody else's deletes nothing", () => {
    const s = stopped();
    const theirs = temp("theirs.");
    mkdirSync(join(s.out, ".."), { recursive: true });
    for (const work of [theirs, `${process.env.TMPDIR}/dzr.x/../../theirs`]) {
      writeFileSync(`${s.out}.unfinished.json`, JSON.stringify({ ...s.whose, work }));
      forget(s.out);
      expect(existsSync(theirs)).toBe(true);
      expect(existsSync(`${s.out}.unfinished.json`)).toBe(false);
    }
  });
});
