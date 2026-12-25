// The proof that the app's screens and the commands say the same of shared containers, on real daemons and a real engine:
// after each act, what `doze-app said` reads through the pages' own models is compared with `doze containers` and
// `doze status`, and the time is taken from the act, and from the daemon's own word, to the screens'.
//
//   just shared-screens --doze target/debug/doze --app target/debug/doze-app --set DIR [--images DIR] [--shots DIR] [--idle SECONDS] [--keep]
//
//   --app     a doze-app built with `--features capture`
//   --set     an engine set; --images  an engine's data with the images in it, never run on (shared.ts says both)
//   --shots   draws the shared page in three states of the run into this folder
//   --idle    so long the shared page stays open while its wakeups are counted (with --shots)
//
// It touches nothing of the person's: no names, no port of the machine's own, HOME and DOZE_HOME in a temporary folder.

import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { Engine } from "./shared-engine";
import { Written } from "./shared-model";
import { freePorts } from "./shared-port";
import { Screens } from "./shared-said";
import { World } from "./shared-world";
import { run, say, sleep } from "./sys";

const { values: a } = parseArgs({
  options: { doze: { type: "string" }, app: { type: "string" }, set: { type: "string" }, images: { type: "string" }, shots: { type: "string" }, idle: { type: "string", default: "30" }, keep: { type: "boolean" } },
});
if (!a.doze || !a.app || !a.set) {
  console.error("shared-screens: --doze, --app and --set are needed");
  process.exit(2);
}
const app = resolve(a.app);
const PG = "postgres-18";
const OWN = "analytics";
const LEFT = "left";

const work = mkdtempSync(join(tmpdir(), "/"));
const home = join(work, "h");
mkdirSync(join(home, "shared"), { recursive: true });
writeFileSync(join(home, "shared", "names-off"), "");
const env: Record<string, string> = {
  PATH: "/usr/bin:/bin:/usr/sbin:/sbin", TMPDIR: tmpdir(), HOME: work, DOZE_HOME: home, LANG: "en_US.UTF-8", DOZE_ZONE: "off", DOZE_NO_UPDATE_NOTIFIER: "1",
};
const engine = new Engine(home, resolve(a.set), env);
const world = new World(resolve(a.doze), "", work, home, env, engine);
const screens = new Screens(app, world);

/** The page of one, drawn off the screen from the run as it is. */
async function shot(as: string, name: string, more: string[] = []): Promise<void> {
  if (!a.shots) return;
  const out = join(resolve(a.shots), `${as}.png`);
  const r = await run([app, "shot", "--home", home, "--stack", "alpha", "--screen", "containers", "--select", `shared:${name}`, "--mode", "dark", "--size", "1280x1000", "--out", out, ...more], { env, timeoutMs: 120_000 });
  say(r.code === 0 && existsSync(out) ? `     shot ${out}` : `     no shot of ${as}: ${r.err.slice(-300)}`);
}

/** How often the app wakes the processor while the page of `name` is open and nothing happens. */
async function idle(name: string): Promise<void> {
  if (!a.shots) return;
  const s = Number(a.idle);
  const p = Bun.spawn([app, "shot", "--home", home, "--stack", "alpha", "--screen", "containers", "--select", `shared:${name}`, "--mode", "dark", "--size", "1280x1000", "--wait", String((s + 25) * 1000), "--out", join(work, "idle.png")], { env, stdout: "ignore", stderr: "ignore" });
  await sleep(15_000);
  for (const [who, pid] of [["the app with the page open", p.pid], ["its hub alone", screens.pid]] as const) {
    const r = await run(["top", "-l", "2", "-s", String(Math.floor(s / 2)), "-pid", String(pid), "-stats", "pid,cpu,idlew,csw"], { env, timeoutMs: 120_000 });
    const rows = r.out.split("\n").filter((l) => l.trim().startsWith(`${pid} `)).map((l) => l.trim().split(/\s+/));
    const [x, y] = rows.map((w) => Number(w[2]?.replace(/\D/g, "")));
    say(`     ${who}: ${(((y ?? 0) - (x ?? 0)) / Math.floor(s / 2)).toFixed(1)} idle wakeups a second, ${rows[1]?.[1]}% CPU`);
  }
  await p.exited;
}

function expect(ok: unknown, what: string): void {
  if (!ok) throw new Error(what);
}

async function main(): Promise<number> {
  if (a.images) {
    mkdirSync(join(home, "containers"));
    const r = await run(["cp", process.platform === "darwin" ? "-cR" : "-R", a.images, join(home, "containers", "data")]);
    if (r.code !== 0) throw new Error(r.err);
  }
  await engine.start();
  await engine.pull("postgres:18");
  const [pa, pb, pc, pd, pr] = (await freePorts(5)) as [number, number, number, number, number];
  const alpha = world.add("alpha", pa, { shared: "postgres:18" });
  const beta = world.add("beta", pb, { shared: "postgres:18" });
  const gamma = world.add("gamma", pc, { shared: "postgres:18", as: OWN });
  const rac = world.add("rac", pr, { shared: "postgres:18", timezone: "Asia/Kolkata" });
  await screens.start();
  await screens.step("nothing is shared yet", null, {}, async () => {});
  await screens.step("three projects start", PG, { word: "awake" }, async () => {
    for (const m of [alpha, beta, gamma]) await world.up(m);
  });
  await shot("real-awake", PG);
  await idle(PG);
  await screens.step("sleep, by the page's button", PG, { word: "asleep" }, () => screens.act(`sleep ${PG}`));
  await screens.step("a connection wakes it", PG, { word: "awake" }, () => world.writes(alpha));
  await screens.step("restart, by the page's button", PG, { word: "awake" }, () => screens.act(`restart ${PG}`));
  await screens.step("off, by the page's button", PG, { word: "off" }, () => screens.act(`off ${PG}`));
  await shot("real-off", PG);
  await screens.step("on, by the page's button", PG, { word: "awake" }, async () => {
    await screens.act(`on ${PG}`);
    await world.writes(alpha);
  });
  await screens.step("beta changes it, agreed to", PG, { word: "awake" }, async () => {
    world.rewrite(beta, { shared: "postgres:18", timezone: "Asia/Kolkata" });
    const refused = await world.in(beta, "up", "api");
    say(`     without --change-shared: exit ${refused.code}`);
    await world.up(beta, "--change-shared");
    await world.writes(beta);
  });
  const other = { shared: "postgres:18", timezone: "Asia/Kolkata", volume: "store" };
  await screens.step("beta's start asks to change its volume, and rac joins before the yes", PG, { word: "awake", users: ["alpha", "beta", "rac"] }, async () => {
    world.rewrite(beta, other);
    const first = await screens.act("up beta");
    expect(first.question?.startsWith("alpha uses postgres-18 too"), `alpha's use is asked about: ${first.question}`);
    expect(first.says?.some((l) => l.includes('starts without what is in volume "data"') && l.includes("to have it back")), `its data is said: ${first.says}`);
    await world.up(rac);
    const second = await screens.act("yes beta");
    expect(second.says?.[0] === "rac uses postgres-18 now too", `rac is new: ${second.says}`);
    const third = await screens.act("yes beta");
    expect(!third.question && !third.without?.length, "the yes covers all of it, and nothing is said twice");
    beta.wrote = new Written(beta.name);
    await world.writes(beta);
    await world.down(rac);
  });
  await screens.step("reset, by the page's button", PG, { word: "awake" }, async () => {
    await screens.act(`reset ${PG}`);
    await world.writes(beta);
  });
  await screens.step("alpha goes down", PG, { runs: ["beta"] }, () => world.down(alpha));
  await screens.step("their daemon is killed", PG, { again: true }, async () => {
    const pid = world.pid("shared");
    if (!pid) throw new Error("no shared daemon runs");
    process.kill(pid, "SIGKILL");
  });
  await screens.step("gamma, alone, starts with another volume: said once", OWN, { word: "awake" }, async () => {
    world.rewrite(gamma, { shared: "postgres:18", as: OWN, volume: "store" });
    const first = await screens.act("up gamma");
    expect(!first.question && first.without?.length === 1 && first.without[0]?.includes('volume "data"'), `it is said: ${JSON.stringify(first)}`);
    const again = await screens.act("up gamma");
    expect(!again.without?.length, "it is said once");
    gamma.wrote = new Written(gamma.name);
    await world.writes(gamma);
  });
  await screens.step("gamma uses the other one", OWN, { users: [] }, async () => {
    world.rewrite(gamma, other);
    // What it has now stays behind, in the other one: that is asked about.
    await world.up(gamma, "-y");
  });
  await screens.step("delete, by the page's button", OWN, { gone: true }, () => screens.act(`delete ${OWN}`));
  const delta = world.add("delta", pd, { shared: "postgres:18", as: LEFT });
  await screens.step("delta goes down, and its doze.hcl is gone", LEFT, { users: ["delta"], unwritten: ["delta"] }, async () => {
    await world.up(delta);
    await world.down(delta);
    rmSync(join(delta.dir, "doze.hcl"));
  });
  await screens.step("delete, which lets go of delta", LEFT, { gone: true }, () => screens.act(`delete ${LEFT}`));
  await screens.step("every project is down and their daemon ends", PG, { recorded: true }, async () => {
    await world.down(beta);
    await world.down(gamma);
    const pid = world.pid("shared");
    // It ends so by itself after ten minutes without a user.
    if (pid) process.kill(pid, "SIGTERM");
  });
  await shot("real-away", PG);
  return screens.wrong;
}

let ending: Promise<void> | null = null;
function end(): Promise<void> {
  ending ??= screens.stop().then(() => world.end()).finally(() => {
    if (a.keep) say(`kept: ${work}`);
    else rmSync(work, { recursive: true, force: true });
  });
  return ending;
}
for (const s of ["SIGINT", "SIGTERM"] as const) process.on(s, () => void end().then(() => process.exit(130)));

let wrong = 1;
try {
  wrong = await main();
} catch (e) {
  say(`shared-screens: ${e instanceof Error ? e.message : String(e)}`);
} finally {
  await end();
}
say(wrong === 0 ? "the screens and the commands say the same" : `FAILED: ${wrong}`);
process.exit(wrong ? 1 : 0);
