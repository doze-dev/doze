// The command that wrote a block into doze.hcl is gone (2026-12-26): a block is written by hand, from the website's
// recipes. No text of doze sends anybody to it. What is allowed to name it is its own answer, with that answer's tests,
// and the dated records of docs/port/weight. When the answer goes, the list goes with it.
import { expect, test } from "bun:test";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "../..");
const NAMED = /\bdoze(<\/code>)?[ \u00a0]add(?![\w-])/;
const ALLOWED = [
  "crates/doze-cli/src/cmd/add.rs",
  "crates/doze-cli/src/cli/setup.rs",
  "crates/doze-cli/src/diag/ids.rs",
  "crates/doze-cli/tests/transcripts/add-gone.txt",
  "tools/ci-plan/no-add.test.ts",
];

test("no text names the command that is gone", async () => {
  const listed = Bun.spawnSync(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], { cwd: ROOT });
  expect(listed.exitCode).toBe(0);
  const files = listed.stdout.toString().split("\0").filter((f) => f && !f.startsWith("docs/port/weight/"));
  expect(files.length).toBeGreaterThan(500);
  const found: string[] = [];
  for (const f of files) {
    const file = Bun.file(join(ROOT, f));
    // A file that is deleted and not committed yet is still listed.
    if (ALLOWED.includes(f) || !(await file.exists())) continue;
    if (NAMED.test(await file.text())) found.push(f);
  }
  expect(found).toEqual([]);
});

test("what it looks for is found", () => {
  for (const s of ["run `doze add postgres`", "doze add", "doze add <what>"]) expect(NAMED.test(s)).toBe(true);
  for (const s of ["doze adds one", "doze address", "a doze add-on"]) expect(NAMED.test(s)).toBe(false);
});

test("a recipe's page that a text names is one the website has", async () => {
  const add = await Bun.file(join(ROOT, "crates/doze-cli/src/cmd/add.rs")).text();
  const list = /const PAGES: \[&str; (\d+)\] = \[([^\]]*)\]/.exec(add);
  const pages = [...(list?.[2] ?? "").matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  expect(pages.length).toBe(Number(list?.[1]));
  const listed = Bun.spawnSync(["git", "grep", "-hoIE", "doze-dev\\.com/recipes/[a-z0-9-]+", "--", ".", ":!crates/doze-cli/src/cmd/add.rs"], { cwd: ROOT });
  const named = new Set(listed.stdout.toString().trim().split("\n").map((l) => l.split("/recipes/")[1]));
  expect(named.size).toBeGreaterThan(1);
  expect([...named].filter((n) => !pages.includes(n))).toEqual([]);
});
