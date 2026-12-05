// What the planner would have run for the pull requests already merged into main: each merge commit's first parent is the
// base, its second the pull request.
//
//   bun tools/ci-plan/replay.ts [count]      (default 60; from origin/main)
//
// Minutes are estimates: each job's median from 12 CI runs of 2026-11-30 to 12-04 (cold caches), and the per-crate jobs
// scaled by the share of crates they test. They compare plans; they are not a forecast of wall time.
import { planFor } from "./plan";

const MEDIAN: Record<string, number> = {
  check: 35, windows: 5.5, os: 10.7 + 9.8 + 12.8 + 16.3, modules: 11, "windows-kafka": 26,
  "macos-app": 30, "macos-check": 45, "macos-os": 10, "macos-modules": 6.5,
  "weight-kafka": 9, "weight-aws": 5, "weight-doze": 2.5, web: 1.3, "console-check": 1.3, "console-e2e": 96, "supply-chain": 1, fuzz: 60,
};
/** Today's run: every job, every time (27 jobs). */
const TODAY = 394.5;
const SCALED = new Set(["check", "windows", "macos-check"]);

const count = Number(process.argv[2] ?? 60);
const git = (...a: string[]) => Bun.spawnSync(["git", ...a], { stdout: "pipe" }).stdout.toString().trim();
const merges = git("log", "--first-parent", "--merges", `-${count}`, "--format=%H %s", "origin/main").split("\n").filter(Boolean);
let total = 0;
let full = 0;
const skippedJobs = new Map<string, number>();
const rows: string[] = [];
for (const line of merges) {
  const [sha, ...subject] = line.split(" ");
  const pr = subject.join(" ").match(/#(\d+)/)?.[1] ?? "?";
  let p: ReturnType<typeof planFor>;
  try {
    p = planFor(`${sha}^1`, `${sha}^2`);
  } catch (e) {
    rows.push(`| #${pr} | error | ${String(e).slice(0, 60)} |`);
    continue;
  }
  const share = p.full ? 1 : p.crates.length / 105;
  let mins = 0;
  for (const [name, j] of Object.entries(p.jobs)) {
    if (!j.run) {
      skippedJobs.set(name, (skippedJobs.get(name) ?? 0) + 1);
      continue;
    }
    let m = MEDIAN[name] ?? 0;
    if (SCALED.has(name)) m = m * (0.25 + 0.75 * share);
    if (name === "windows-kafka") m = m * (p.windowsKafka.length / 5);
    if (name === "fuzz") m = p.full ? 60 : 3 + 1.2 * p.fuzz.length;
    mins += m;
  }
  total += mins;
  if (p.full) full++;
  const ran = Object.values(p.jobs).filter((j) => j.run).length;
  rows.push(`| #${pr} | ${p.full ? "full" : `${p.changed.length}→${p.crates.length} crates`} | ${ran}/17 jobs | ~${Math.round(mins)} min | ${p.full ? p.why.slice(0, 70) : Object.entries(p.jobs).filter(([, j]) => !j.run).map(([n]) => n).join(" ").slice(0, 70)} |`);
}
console.log("| PR | scope | jobs | runner-min | full because / skipped |\n|---|---|---|---|---|");
console.log(rows.join("\n"));
const n = merges.length;
console.log(`\n${n} PRs: ${full} full. Runner-minutes per PR: ~${Math.round(total / n)} (today ${TODAY}): ${Math.round((1 - total / n / TODAY) * 100)}% less.`);
console.log("Times each job was skipped:", [...skippedJobs].sort((a, b) => b[1] - a[1]).map(([k, v]) => `${k} ${v}`).join(", "));
