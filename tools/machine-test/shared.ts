// The proof that projects can share containers and lose nothing: real projects and images, a containers engine and a doze
// home of its own, and one failure after another. After each step every project that runs reads back exactly the rows it
// wrote, its task has run once in the data that is there, none of its apps was let in before that task, and no file of the
// home and nothing doze printed holds a value of a container's environment.
//
//   just shared-proof --doze target/debug/doze --set DIR [--old DOZE] [--images DIR] [--random N] [--seed S] [--only a,b] [--keep] [--signals]
//
//   --doze    the doze to test
//   --old     an older one, for the upgrade steps, which are left out without it: both built with a release's number
//             (`DOZE_VERSION=v0.9.0 cargo build -p doze-cli`, copied away, then v0.9.1), as two development builds are the
//             same age
//   --set     an engine set: the pinned release's (`cargo xtask engine-pin` fetches it and prints its folder)
//   --images  an engine's data folder kept between runs, so that Postgres is pulled once; made when it is not there, and
//             never run on: each run has a clone of it
//   --random  after the first step, N steps in random order instead of the fixed list
//   --seed    the order's seed; it is printed, and the same seed gives the same order
//   --only    these steps, in this order (`first` comes before them)
//   --keep    leave the throwaway folder for reading
//   --signals write down who asks a daemon to stop, and fail when it was nobody of this proof (a Mac)
//
// It touches nothing of the person's: no launchd job, no sudo, names off, ports that were free, HOME and DOZE_HOME in a
// temporary folder. It needs a Mac or Linux with the engine set, about 2 GB of memory, and the network once.

import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Engine } from "./shared-engine";
import { order, parse, random } from "./shared-model";
import { IMAGES as OTHERS } from "./shared-images";
import { ANALYTICS, ANY, IMAGE, IN_ORDER, scene, STEPS } from "./shared-steps";
import { Signals } from "./shared-signals";
import { World } from "./shared-world";
import { run, say } from "./sys";

const IMAGES = [...Object.values(IMAGE), ...OTHERS];

const args = parse(process.argv.slice(2), { seed: Math.floor(Math.random() * 1e9) });
if (typeof args === "string") {
  console.error(`shared-proof: ${args}`);
  process.exit(2);
}
const unknown = args.only.filter((s) => !STEPS[s]);
if (unknown.length) {
  console.error(`shared-proof: no step ${unknown.join(", ")}; there are ${Object.keys(STEPS).join(", ")}`);
  process.exit(2);
}

/** `count` free ports, each still free with 1000 and with 2000 added (a project's own container and its second app have
 * those). None is one that a doze gives its services (20,000 to 32,000, `doze-engine/src/ports.rs`) or that macOS hands out
 * (from 49,152): somebody else here may be about to use it. */
async function freePorts(count: number): Promise<number[]> {
  const free = (port: number) =>
    new Promise<boolean>((ok) => {
      const s = createServer();
      s.once("error", () => ok(false));
      s.listen(port, "127.0.0.1", () => s.close(() => ok(true)));
    });
  const found: number[] = [];
  while (found.length < count) {
    const port = 33_000 + Math.floor(Math.random() * 12_000);
    const near = found.some((p) => [0, 1000, 2000].includes(Math.abs(p - port)));
    if (!near && (await free(port)) && (await free(port + 1000)) && (await free(port + 2000))) found.push(port);
  }
  return found;
}

// A daemon's socket path must fit, so the names are short and the path is the one with no link in it resolved
// (/var/folders, not /private/var/folders).
const work = mkdtempSync(join(tmpdir(), "/"));
const home = join(work, "h");
const socket = join(home, "projects/shared-00000000/run/doze.admin.sock");
if (socket.length > 103) {
  console.error(`shared-proof: TMPDIR is too long for a socket: ${socket} is ${socket.length} bytes, and 103 fit`);
  rmSync(work, { recursive: true });
  process.exit(2);
}
mkdirSync(home);
// This machine's names service is in use: no daemon here joins it, neither a project's nor that of the shared containers,
// which has names on unless this file is there.
mkdirSync(join(home, "shared"));
writeFileSync(join(home, "shared", "names-off"), "");
const env: Record<string, string> = {
  PATH: process.env.PATH ?? "/usr/bin:/bin",
  TMPDIR: tmpdir(),
  HOME: work,
  DOZE_HOME: home,
  LANG: "en_US.UTF-8",
  DOZE_ZONE: "off",
  // A release build would ask the network for a newer one.
  DOZE_NO_UPDATE_NOTIFIER: "1",
};
let signals: Signals | null = null;
const engine = new Engine(home, resolve(args.set), env);
const world = new World(resolve(args.doze), args.old && resolve(args.old), work, home, env, engine);

async function images(): Promise<void> {
  const data = join(home, "containers", "data");
  if (args instanceof Object && args.images && existsSync(args.images)) {
    mkdirSync(join(home, "containers"));
    // A clone on APFS, a copy elsewhere.
    const r = await run(["cp", process.platform === "darwin" ? "-cR" : "-R", args.images, data]);
    if (r.code !== 0) throw new Error(r.err);
  }
  await engine.start();
  for (const i of IMAGES) await engine.pull(i);
  if (args instanceof Object && args.images && !existsSync(args.images)) {
    await engine.stop();
    cpSync(data, args.images, { recursive: true });
    await engine.start();
  }
}

/** The steps of `all` this run has what it takes for. */
function can(all: string[]): string[] {
  const left = all.filter((n) => !world.old && STEPS[n]?.upgrades);
  if (left.length) say(`left out, as there is no --old: ${left.join(" ")}`);
  return all.filter((n) => !left.includes(n));
}

async function main(a: Exclude<typeof args, string>): Promise<number> {
  const names = a.only.length ? ["first", ...a.only.filter((n) => n !== "first")] : a.random ? ["first", ...order(can(ANY), a.random, random(a.seed))] : can(IN_ORDER);
  if (a.random) say(`seed ${a.seed}: ${names.join(" ")}`);
  await images();
  if (a.signals) {
    signals = await Signals.build(work, [world.doze, world.old]);
    Object.assign(world.env, signals.env);
  }
  const [pa, pb, pc, pd, pe, pf] = (await freePorts(6)) as [number, number, number, number, number, number];
  world.add("alpha", pa, { shared: IMAGE.eighteen });
  world.add("beta", pb, { shared: IMAGE.eighteen });
  world.add("gamma", pc, { shared: IMAGE.eighteen, as: ANALYTICS });
  // Up only for the steps that are about them.
  world.add("bare", pd, { shared: IMAGE.eighteen, as: "unnamed", bare: true });
  world.add("lone", pe, { own: pe + 1000, bare: true });
  world.add("twin", pf, { shared: IMAGE.eighteen, as: "twins", twice: true });
  for (const [i, name] of names.entries()) {
    const step = STEPS[name];
    if (!step) continue;
    const from = performance.now();
    let wrong: string[];
    try {
      await step.run(world);
      wrong = await world.check();
    } catch (e) {
      wrong = [e instanceof Error ? e.message : String(e)];
    }
    wrong.push(...(signals?.strange() ?? []).map((l) => `asked to stop by nobody here: ${l}`));
    const took = ((performance.now() - from) / 1000).toFixed(1);
    say(`${wrong.length ? "FAIL" : "ok  "} ${String(i + 1).padStart(2)} ${name.padEnd(20)} ${took.padStart(6)}s  ${step.title}`);
    if (wrong.length) {
      for (const w of wrong) say(`       ${w}`);
      say(await scene(world));
      if (a.random) say(`again: --random ${a.random} --seed ${a.seed}`);
      return 1;
    }
  }
  return 0;
}

let ending: Promise<void> | null = null;
function end(): Promise<void> {
  ending ??= world.end().finally(() => {
    if (args instanceof Object && args.keep) say(`kept: ${work}`);
    else rmSync(work, { recursive: true, force: true });
  });
  return ending;
}
for (const s of ["SIGINT", "SIGTERM"] as const) process.on(s, () => void end().then(() => process.exit(130)));

let code = 2;
try {
  code = await main(args);
} catch (e) {
  say(`shared-proof: ${e instanceof Error ? e.message : String(e)}`);
} finally {
  await end();
}
say(code === 0 ? "every step passed" : "FAILED");
process.exit(code);
