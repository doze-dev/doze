// What each doze-kafka build carries, read from `cargo tree`:
//
//   bun tools/check-kafka-trees.ts        (from anywhere; the root is found from this file)
//
// It fails (exit 1) when
//   1. the lean build (`--no-default-features`, the standalone download) names axum, hyper, tower, http or kafka-console:
//      it must carry no HTTP;
//   2. the default build (what doze runs) lacks axum, hyper or kafka-console: the console is in the default build, and
//      `default = []` would silently take it out while the size limits, being upper bounds, would not notice.
// Only the standard library is used.

import { resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const problems: string[] = [];

function tree(lean: boolean): Set<string> {
  const args = ["cargo", "tree", "-p", "doze-kafka", "-e", "normal", "--prefix", "none"];
  if (lean) args.push("--no-default-features");
  const r = Bun.spawnSync(args, { cwd: root });
  if (r.exitCode !== 0) {
    console.log(`FAIL  cargo tree failed: ${r.stderr.toString().slice(0, 200)}`);
    process.exit(1);
  }
  return new Set(r.stdout.toString().split("\n").map((l) => l.split(" ")[0]));
}

const lean = tree(true);
const bad = ["axum", "hyper", "tower", "http", "kafka-console"].filter((n) => lean.has(n));
if (bad.length) problems.push(`the lean build's tree has ${bad.join(", ")}`);

const full = tree(false);
const missing = ["axum", "hyper", "kafka-console"].filter((n) => !full.has(n));
if (missing.length) problems.push(`the default build's tree lacks ${missing.join(", ")}: the console is not in the default build`);

console.log(`kafka trees: lean ${lean.size - 1} packages with no HTTP, default ${full.size - 1} packages with the console`);
for (const p of problems) console.log(`FAIL  ${p}`);
process.exit(problems.length ? 1 : 0);
