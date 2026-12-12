// The reachability suite's runner (docs/port/names/reachability.md, "The reachability suite"): runs one slice of
// checks.ts and writes one proof file, in the machine test's style.
//
//   just reach --where mac --stack ../doze-examples/shop [--with-engine] [--only R-1.1,R-1.16] [--doze BIN]
//              [--proof-dir DIR] [--dry-run]
//   just reach --where vm | --where ci
//
// --where mac runs against a stack that is already up. It only connects: it changes no file and starts nothing, and
// wakes what it touches as any client does. --with-engine adds the checks that run a container on this machine's
// engine (doze containers run, docker build on the engine's socket); they leave nothing behind.
//
// Each check ends as pass, fail, gap (a gap the note lists, still open), fixed (a listed gap that now works: change
// the note's row), or skipped (a program it needs is not on PATH). The run exits 1 if any check failed, else 0.

import { mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { type Check, judge, render, slice, type Verdict, type Where } from "./checks";

const repo = resolve(import.meta.dir, "../..");
const LIMIT_MS = 60_000;

export interface Args {
  where: Where;
  stack: string | null;
  engine: boolean;
  only: string[];
  doze: string;
  proofDir: string;
  dry: boolean;
}

export function parseArgs(argv: string[]): Args | string {
  const a: Args = {
    where: "mac",
    stack: null,
    engine: false,
    only: [],
    doze: "doze",
    proofDir: join(tmpdir(), "doze-reach"),
    dry: false,
  };
  let where: string | null = null;
  for (let i = 0; i < argv.length; i++) {
    const take = () => argv[++i] ?? "";
    switch (argv[i]) {
      case "--where":
        where = take();
        break;
      case "--stack":
        a.stack = take();
        break;
      case "--with-engine":
        a.engine = true;
        break;
      case "--only":
        a.only = take().split(",").filter(Boolean);
        break;
      case "--doze":
        a.doze = take();
        break;
      case "--proof-dir":
        a.proofDir = take();
        break;
      case "--dry-run":
        a.dry = true;
        break;
      default:
        return `unknown argument ${argv[i]}`;
    }
  }
  if (where !== "mac" && where !== "vm" && where !== "ci") return "--where must be mac, vm or ci";
  a.where = where;
  if (a.where === "mac" && !a.stack) return "--where mac needs --stack <dir> (a stack that is up)";
  return a;
}

/** The variables a command's words are filled from. */
export function vars(a: Args): Record<string, string> {
  const dir = a.stack ? resolve(a.stack) : "";
  return { stack: dir ? basename(dir) : "", dir, doze: a.doze, udp: `bun ${join(repo, "tools/reach/udp.ts")}` };
}

export interface Result {
  check: Check;
  verdict: Verdict;
  exit: number;
  ms: number;
  out: string;
}

async function runOne(c: Check, v: Record<string, string>): Promise<Result> {
  const missing = (c.needs ?? []).filter((p) => !Bun.which(p));
  if (missing.length > 0) return { check: c, verdict: "skipped", exit: -1, ms: 0, out: `needs ${missing.join(", ")}` };
  const argv = render(c.cmd, v);
  const start = performance.now();
  const p = Bun.spawn(argv, { cwd: v.dir || repo, stdout: "pipe", stderr: "pipe", timeout: LIMIT_MS });
  const [out, err, exit] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  const ms = Math.round(performance.now() - start);
  const text = `${out}${err}`;
  return { check: c, verdict: judge(c, exit, text, v), exit, ms, out: text };
}

/** The proof file's text: one line per check, then each check's output. */
export function proof(a: Args, results: Result[], when: Date): string {
  const lines = [`doze reachability suite, --where ${a.where}${a.stack ? ` --stack ${a.stack}` : ""}, ${when.toISOString()}`, ""];
  for (const r of results) {
    lines.push(`${r.verdict.toUpperCase().padEnd(7)} ${r.check.id.padEnd(7)} ${r.check.proto} ${r.check.mode} ${r.ms} ms  ${r.check.what}`);
    if (r.check.gap) lines.push(`        gap: ${r.check.gap}`);
  }
  lines.push("");
  for (const r of results) {
    lines.push(`── ${r.check.id} exit ${r.exit}`, r.out.trimEnd(), "");
  }
  return `${lines.join("\n")}\n`;
}

async function main(): Promise<number> {
  const a = parseArgs(process.argv.slice(2));
  if (typeof a === "string") {
    console.error(`reach: ${a}`);
    return 64;
  }
  const v = vars(a);
  const checks = slice(a.where, a.engine, a.only);
  if (a.dry) {
    for (const c of checks) console.log(`${c.id}: ${render(c.cmd, v).join(" ")}`);
    return 0;
  }
  const results: Result[] = [];
  for (const c of checks) {
    const r = await runOne(c, v);
    console.log(`${r.verdict.toUpperCase().padEnd(7)} ${c.id.padEnd(7)} ${r.ms} ms  ${c.what}`);
    results.push(r);
  }
  const when = new Date();
  mkdirSync(a.proofDir, { recursive: true });
  const file = join(a.proofDir, `reach-${a.where}-${when.toISOString().replace(/[:.]/g, "-")}.log`);
  writeFileSync(file, proof(a, results, when));
  console.log(`proof: ${file}`);
  return results.some((r) => r.verdict === "fail") ? 1 : 0;
}

if (import.meta.main) process.exit(await main());
