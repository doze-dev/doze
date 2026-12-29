// tap.sh against a tap on this disk, and a `gh` that keeps its pull requests in a file.
import { expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Each starts many programs, and the Mac may be busy.
setDefaultTimeout(60_000);

function tap() {
  const dir = mkdtempSync(join(tmpdir(), "taptest."));
  const [bare, seed, bin, files] = ["tap.git", "seed", "bin", "files"].map((d) => join(dir, d));
  const git = (cwd: string, ...a: string[]) => {
    const r = Bun.spawnSync(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-C", cwd, ...a]);
    if (r.exitCode !== 0) throw new Error(`git ${a.join(" ")}: ${r.stderr}`);
    return r.stdout.toString().trim();
  };
  for (const d of [seed, bin, join(files, "Formula"), join(files, "Casks")]) mkdirSync(d, { recursive: true });
  Bun.spawnSync(["git", "init", "-q", "--bare", "-b", "main", bare]);
  git(seed, "init", "-q", "-b", "main");
  git(seed, "commit", "-q", "--allow-empty", "-m", "one");
  git(seed, "push", "-q", bare, "main");
  writeFileSync(join(bin, "gh"), `#!/bin/sh
echo "$*" >> ${dir}/asked
case "$1 $2" in
"repo clone") git clone --quiet "file://${bare}" "$4" ;;
"pr list") if [ -f ${dir}/open ]; then echo 1; else echo 0; fi ;;
"pr create") [ ! -f ${dir}/down ] || exit 1; touch ${dir}/open ;;
esac
`);
  chmodSync(join(bin, "gh"), 0o755);
  const put = (text: string) => {
    for (const kind of ["Formula", "Casks"]) writeFileSync(join(files, kind, "doze-beta.rb"), `  version "0.4.0-beta.1"\n# ${text}\n`);
  };
  put("first");
  const run = () => {
    const r = Bun.spawnSync(["bash", join(import.meta.dir, "tap.sh"), "0.4.0-beta.1", files, "words"], { env: { ...process.env, PATH: `${bin}:${process.env.PATH}` } });
    return { code: r.exitCode, said: r.stdout.toString() + r.stderr.toString() };
  };
  const created = () => readFileSync(join(dir, "asked"), "utf8").split("\n").filter((l) => l.startsWith("pr create")).length;
  return { dir, put, run, created, open: () => existsSync(join(dir, "open")), show: (ref: string) => git(bare, "show", `${ref}:Casks/doze-beta.rb`), git: (...a: string[]) => git(bare, ...a) };
}

test("a pull request with the files, and main as it was", () => {
  const t = tap();
  expect(t.run().code).toBe(0);
  expect(t.show("doze-0.4.0-beta.1")).toContain("# first");
  expect(t.git("rev-list", "--count", "main")).toBe("1");
  expect([t.open(), t.created()]).toEqual([true, 1]);
});

test("a run that failed after its push is run again, with what is there then", () => {
  const t = tap();
  writeFileSync(join(t.dir, "down"), "");
  expect(t.run().code).toBe(1);
  Bun.spawnSync(["rm", join(t.dir, "down")]);
  t.put("second");
  const again = t.run();
  expect([again.code, again.said.includes("rejected")]).toEqual([0, false]);
  expect(t.show("doze-0.4.0-beta.1")).toContain("# second");
  expect(t.open()).toBe(true);
  // Once more: no second pull request.
  const third = t.run();
  expect([third.code, t.created()]).toEqual([0, 2]);
  expect(third.said).toContain("is open already");
});

test("a tap that has the files already is a good end", () => {
  const t = tap();
  t.run();
  t.git("update-ref", "refs/heads/main", "refs/heads/doze-0.4.0-beta.1");
  const r = t.run();
  expect([r.code, t.created()]).toEqual([0, 1]);
  expect(r.said).toContain("nothing to merge");
});
