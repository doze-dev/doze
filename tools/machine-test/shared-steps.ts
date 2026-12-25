// The steps of the shared-containers proof: what happens to projects that share containers by name, each one
// failure or one ordinary thing. After each, `World.check` has every project read back what it wrote. A step leaves
// every project it touched up again, so any order of them is a run.

import { statSync } from "node:fs";
import { join } from "node:path";
import type { Member, World } from "./shared-world";
import { Written } from "./shared-model";
import { type Database, PAUSE, SECRET, shareName } from "./shared-stacks";
import { others } from "./shared-images";
import { listen, type Listening } from "./shared-port";
import { alive, say, sleep } from "./sys";

/** When `reset-killed` kills, in ms after the reset was asked for: the next each time. */
const CUTS = [40, 80, 10, 150, 60, 100, 25, 300];
let cuts = 0;

/** The images the projects ask for. */
export const IMAGE = { eighteen: "postgres:18", seventeen: "postgres:17" };
/** The name doze gives the shared container of the first. */
export const EIGHTEEN = "postgres-18";
/** Another container of the same image, with a name of its own. */
export const ANALYTICS = "analytics";

export type Step = { title: string; run: (w: World) => Promise<void>; /** Not picked at random: it needs its place. */ once?: boolean; /** It needs an older doze. */ upgrades?: boolean };

const both = (w: World): [Member, Member] => [w.get("alpha"), w.get("beta")];

function need(ok: boolean, why: string): void {
  if (!ok) throw new Error(why);
}

async function until(what: string, seconds: number, ok: () => boolean | Promise<boolean>): Promise<void> {
  const end = performance.now() + seconds * 1000;
  while (!(await ok())) {
    need(performance.now() < end, `${what}: not within ${seconds}s`);
    await sleep(100);
  }
}

/** Writes through `m` for as long as `during` takes; every answer is on the record. */
async function writing(w: World, m: Member, during: Promise<void>): Promise<void> {
  let on = true;
  const done = during.finally(() => {
    on = false;
  });
  let sent = 0;
  const loop = (async () => {
    while (on) {
      sent += 1;
      await w.write(m);
      await sleep(PAUSE);
    }
  })();
  await Promise.all([done, loop]);
  say(`    ${m.name} sent ${sent} rows meanwhile`);
}

/** The shared daemon killed, and back by itself exactly once though several projects saw it go. */
async function killShared(w: World): Promise<void> {
  const pid = w.pid("shared");
  need(pid !== null, "no shared daemon runs");
  const before = w.served("shared");
  process.kill(pid as number, "SIGKILL");
  await until("the shared daemon is back", 60, () => w.pid("shared") !== null && w.pid("shared") !== pid);
  await sleep(3_000);
  const again = w.served("shared") - before;
  need(again === 1, `it was started ${again} times, not once`);
}

/** `name` reset by its own daemon, asked until it says that it is done: what the plan lists is what is agreed to. */
async function resetShared(w: World, name: string, seconds = 120): Promise<void> {
  const end = performance.now() + seconds * 1000;
  for (;;) {
    const plan = await w.asked("resetplan", name).catch(() => null);
    const agreed = plan?.reset?.deletes?.map((d) => d.name) ?? [];
    const said = await w.asked("reset", name, { agreed }).catch((e) => ({ ok: false, error: String(e) }));
    const left = said.reset?.leaves ?? [];
    need(left.length === 0, `the reset of ${name} left ${JSON.stringify(left)}`);
    if (said.ok) return;
    need(performance.now() < end, `${name} was not reset: ${said.error}`);
    await sleep(500);
  }
}

/** The shared container that `members` use reset while `during` goes on: each of them starts from nothing, by itself. */
async function emptied(w: World, during: (reset: Promise<void>) => Promise<void>, members: Member[] = both(w)): Promise<void> {
  const users = members.map((m) => ({ m, last: m.wrote.last }));
  await during(resetShared(w, shareName(members[0]?.db as Database) as string));
  for (const { m, last } of users) m.wrote.emptied(last);
}

/** `act` while the app of each that signs in without end runs. It has to have signed in before and after. */
async function looping(w: World, members: Member[], act: () => Promise<void>): Promise<void> {
  const oks = (m: Member) => statSync(join(m.dir, "loop.ok"), { throwIfNoEntry: false })?.size ?? 0;
  const more = async () => {
    const was = members.map(oks);
    await until("the app of each that signs in again and again does so", 60, () => members.every((m, i) => oks(m) > (was[i] as number)));
  };
  // An earlier step may have turned it off.
  for (const m of members) await w.must(m, "on", "loop");
  await Promise.all(members.map((m) => w.must(m, "up", "loop")));
  await more();
  await act();
  await more();
  await Promise.all(members.map((m) => w.must(m, "off", "loop")));
}

/** The container and the volume of the shared `name` deleted by hand, past doze. */
async function deleted(w: World, name: string): Promise<void> {
  const all = JSON.parse((await w.engine.ask("GET", "/containers/json?all=1")).text) as { Id: string; Names: string[] }[];
  const mine = all.filter((c) => c.Names.some((n) => n.includes(name)));
  need(mine.length === 1, `one container is ${name}: ${JSON.stringify(all.map((c) => c.Names))}`);
  need((await w.engine.ask("DELETE", `/containers/${mine[0]?.Id}?force=1`)).ok, "the container is removed");
  const volumes = JSON.parse((await w.engine.ask("GET", "/volumes")).text).Volumes as { Name: string }[];
  const its = volumes.filter((v) => v.Name.includes(name));
  need(its.length === 1, `one volume is ${name}'s: ${JSON.stringify(volumes)}`);
  need((await w.engine.ask("DELETE", `/volumes/${its[0]?.Name}`)).ok, "the volume is removed");
}

/** The volumes that the one container with `part` in its name mounts. */
async function volumesOf(w: World, part: string): Promise<string[]> {
  const all = JSON.parse((await w.engine.ask("GET", "/containers/json?all=1")).text) as { Id: string; Names: string[] }[];
  const its = all.filter((c) => c.Names.some((n) => n.includes(part)));
  need(its.length === 1, `one container is ${part}: ${JSON.stringify(all.map((c) => c.Names))}`);
  const c = JSON.parse((await w.engine.ask("GET", `/containers/${its[0]?.Id}/json`)).text) as { Mounts: { Type: string; Name?: string }[] };
  return c.Mounts.flatMap((m) => (m.Type === "volume" && m.Name ? [m.Name] : [])).sort();
}

/** `m`'s container, which has no volume block, made again for a changed setting and then reset: the rows are kept by the
 * first, and gone with their volume after the second. */
async function bare(w: World, m: Member, part: string, reset: () => Promise<void>, ...up: string[]): Promise<void> {
  const kept = async () => {
    const wrong = await w.check();
    need(wrong.length === 0, wrong.join("\n"));
  };
  await w.up(m);
  await kept();
  const volumes = await volumesOf(w, part);
  need(volumes.length === 1 && /^[0-9a-f]{64}$/.test(volumes[0] as string), `its data is in one unnamed volume: ${volumes}`);
  w.rewrite(m, withZone(m, m.db.timezone ? undefined : "Asia/Tokyo"));
  await w.up(m, ...up);
  await kept();
  need((await volumesOf(w, part)).join() === volumes.join(), `it has other volumes than ${volumes}`);
  await reset();
  await kept();
  const left = await w.engine.ask("GET", `/volumes/${volumes[0]}`);
  need(left.status === 404, `the reset left ${volumes[0]}: ${left.status}`);
  await w.down(m);
}

/** `m`'s database, its container with this time zone in its environment. */
function withZone(m: Member, timezone?: string): Database {
  return { ...m.db, timezone };
}

/** `doze up` in `m` is refused, as `other` uses the container with other settings: nothing is stopped, both ways out are
 * named, and no value is. `-y` is no yes to that. */
async function refused(w: World, m: Member, other: Member): Promise<void> {
  const pids = () => [m.name, other.name, "shared"].map((n) => w.pid(n)).join();
  const before = pids();
  const r = await w.in(m, "up", "api", "-y");
  const said = r.out + r.err;
  need(r.code !== 0, `${m.name} was let change what ${other.name} uses: ${said}`);
  need(said.includes(other.name) && said.includes("TZ") && said.includes("shared_name"), `it says who, what differs, and how out: ${said}`);
  need(!/Asia|Europe/.test(said) && !said.includes(SECRET), `a value is shown: ${said}`);
  need(pids() === before, "something was stopped for a refusal");
}

/** The shared daemon asked to stop, and gone. */
async function stopShared(w: World): Promise<void> {
  const pid = w.pid("shared");
  need(pid !== null, "no shared daemon runs");
  process.kill(pid as number, "SIGTERM");
  await until("the shared daemon is gone", 40, () => !alive(pid as number));
}

/** alpha and the shared daemon run on the older doze, and every other project is down. What was up, for `upAgain`. */
async function onTheOld(w: World): Promise<Member[]> {
  need(w.old !== "", "--old names an older doze");
  const were = [...w.members.values()].filter((m) => m.up);
  for (const m of were) await w.down(m);
  await stopShared(w);
  const now = w.doze;
  w.doze = w.old;
  try {
    await w.up(w.get("alpha"));
  } finally {
    w.doze = now;
  }
  return were;
}

async function upAgain(w: World, were: Member[]): Promise<void> {
  for (const m of were) if (!m.up) await w.up(m);
}

/** `m`'s database is another one for a while. What either holds is kept while the other is used, so both are on the
 * record. A migration runs each time the database is another one than the last time. */
async function elsewhere(w: World, m: Member, there: Database): Promise<void> {
  const [here, kept] = [m.db, m.wrote];
  const place = `${m.name} ${JSON.stringify(there)}`;
  const before = w.kept.get(place);
  const other = before ?? new Written(m.name);
  if (before) other.runs += 1;
  other.after(kept);
  w.kept.set(place, other);
  w.rewrite(m, there);
  const pid = w.pid(m.name);
  const refused = await w.in(m, "up", "api");
  need(refused.code === 9, `with no terminal it asks for -y: ${refused.code}: ${refused.err}`);
  need(/is kept/.test(refused.err), `it says what is kept: ${refused.err}`);
  need(w.pid(m.name) === pid, "nothing was stopped for a question nobody answered");
  m.wrote = other;
  await w.up(m, "-y");
  const was = shareName(here);
  if (was) need(!(await w.users(was)).includes(m.name), `${m.name} still counts as a user of ${was}`);
  const wrong = await w.check();
  need(wrong.length === 0, wrong.join("\n"));
  kept.after(other);
  kept.runs += 1;
  w.rewrite(m, here);
  m.wrote = kept;
  await w.up(m, "-y");
}

export const STEPS: Record<string, Step> = {
  first: {
    title: "first use, both in the same instant",
    once: true,
    run: async (w) => {
      const [a, b] = both(w);
      await Promise.all([w.up(a), w.up(b)]);
      // One with names on takes its turn at this machine's names service: nothing goes on then.
      need(/^127\.0\.0\.1:\d+$/.test(await w.told(EIGHTEEN)), `names are on: ${EIGHTEEN} is at ${await w.told(EIGHTEEN)}`);
      need(w.served("shared") === 1, `the shared daemon served ${w.served("shared")} times, not once`);
      const now = await w.users(EIGHTEEN);
      need(now.join() === "alpha,beta", `both use it: ${now}`);
    },
  },
  sleep: { title: "asleep by itself, two minutes after the last connection", once: true, run: async (w) => w.slept(EIGHTEEN, 200) },
  "wake-alpha": {
    title: "sleep, and woken by alpha",
    run: async (w) => {
      await w.sleeps(EIGHTEEN);
      await w.writes(w.get("alpha"));
    },
  },
  "wake-beta": {
    title: "sleep, and woken by beta",
    run: async (w) => {
      await w.sleeps(EIGHTEEN);
      await w.writes(w.get("beta"));
    },
  },
  "wake-both": {
    title: "sleep, and woken by both in the same instant",
    run: async (w) => {
      await w.sleeps(EIGHTEEN);
      const [a, b] = both(w);
      await Promise.all([w.writes(a), w.writes(b)]);
    },
  },
  down: {
    title: "one project down while the other writes, and up again",
    run: async (w) => {
      const [a, b] = both(w);
      await writing(w, b, w.down(a));
      need((await w.users(EIGHTEEN)).includes("alpha"), "alpha still uses it");
      await w.up(a);
    },
  },
  "kill-project": {
    title: "one project's daemon killed, and up again",
    run: async (w) => {
      const [a, b] = both(w);
      const pid = w.pid("alpha");
      need(pid !== null, "alpha's daemon runs");
      process.kill(pid as number, "SIGKILL");
      await until("it is gone", 10, () => !alive(pid as number));
      await w.writes(b);
      await w.up(a);
    },
  },
  "kill-shared": { title: "the shared daemon killed: back by itself, once", run: killShared },
  "kill-shared-writing": {
    title: "the shared daemon killed while both write",
    run: async (w) => {
      const [a, b] = both(w);
      await writing(w, a, writing(w, b, killShared(w)));
    },
  },
  "port-taken": {
    title: "the shared daemon killed, and a stranger on its port as it comes back: nobody is sent elsewhere",
    run: async (w) => {
      const [port, pid] = [w.port(EIGHTEEN), w.pid("shared")];
      need(pid !== null, "no shared daemon runs");
      process.kill(pid as number, "SIGKILL");
      const stranger = await listen(port, 5);
      need(stranger !== null, `${port} was not free for the stranger`);
      await until("the shared daemon is back", 30, () => w.pid("shared") !== null);
      await sleep(3_000);
      const held = stranger as Listening;
      const before = held.called();
      for (const m of both(w)) {
        need(!(await w.write(m)), `${m.name} wrote while a stranger has the port`);
      }
      const after = held.called();
      await held.close();
      say(`    the stranger was called ${before} times, then ${after - before} by who was asked to write`);
      need(after === before, "an app was let go to the stranger");
      need(w.port(EIGHTEEN) === port, `its port is still ${port}, not ${w.port(EIGHTEEN)}`);
    },
  },
  "stop-shared": {
    title: "the shared daemon stopped on purpose: it stays stopped until it is needed",
    run: async (w) => {
      const pid = w.pid("shared");
      need(pid !== null, "no shared daemon runs");
      process.kill(pid as number, "SIGTERM");
      await until("it is gone", 40, () => !alive(pid as number));
      await sleep(6_000);
      need(w.pid("shared") === null, "it was started again though it was stopped on purpose");
      // The apps are stopped in the end; whoever asks one for something wakes it, and it wakes the daemon.
      await sleep(8_000);
      need(w.pid("shared") === null, "it was started again though nobody asked for anything");
    },
  },
  "kill-engine": {
    title: "the containers engine killed, and started again",
    run: async (w) => {
      await w.engine.kill();
      await sleep(1_000);
      await w.engine.start();
    },
  },
  "reset-writing": {
    title: "reset while both write and an app of each signs in again and again: no app sees it before its task",
    run: async (w) => {
      const [a, b] = both(w);
      await looping(w, [a, b], () => emptied(w, (reset) => writing(w, a, writing(w, b, reset.then(() => sleep(3_000))))));
    },
  },
  "reset-down": {
    title: "reset while beta is down: its task runs when it is up again",
    run: async (w) => {
      const [, b] = both(w);
      await w.down(b);
      await emptied(w, (reset) => reset);
      await w.up(b);
    },
  },
  "reset-killed": {
    title: "the shared daemon killed during a reset or right after it: it is finished, or asked for again",
    run: async (w) => {
      await emptied(w, async (reset) => {
        // Another moment each time: a reset here takes about a tenth of a second, and one that comes after it is of use too.
        const at = cuts++ % CUTS.length;
        await sleep(CUTS[at] as number);
        const cut = !(await Promise.race([reset.then(() => true), sleep(0).then(() => false)]));
        process.kill(w.pid("shared") as number, "SIGKILL");
        await reset;
        say(`    killed after ${CUTS[at]} ms, ${cut ? "before" : "after"} the reset had answered`);
      });
    },
  },
  "volume-gone": {
    title: "its container and volume deleted by hand while both projects are up: their tasks run again",
    run: async (w) => {
      await stopShared(w);
      await deleted(w, EIGHTEEN);
      for (const m of both(w)) m.wrote.emptied();
    },
  },
  "volume-gone-awake": {
    title: "the same while it is awake and an app of each signs in again and again: no app sees it before its task",
    run: async (w) => {
      const [a, b] = both(w);
      await looping(w, [a, b], async () => {
        await Promise.all([w.writes(a), w.writes(b)]);
        const last = [a.wrote.last, b.wrote.last];
        const gone = deleted(w, EIGHTEEN);
        await writing(w, a, writing(w, b, gone.then(() => sleep(12_000))));
        a.wrote.emptied(last[0]);
        b.wrote.emptied(last[1]);
      });
    },
  },
  differs: {
    title: "beta wants another setting while alpha uses it: refused, and nothing is stopped",
    run: async (w) => {
      const [a, b] = both(w);
      const was = b.db;
      w.rewrite(b, withZone(b, "Asia/Kolkata"));
      await writing(w, a, refused(w, b, a));
      w.rewrite(b, was);
      await w.up(b);
    },
  },
  "change-agreed": {
    title: "beta changes a setting for both while alpha writes: nothing is lost, and alpha's next up waits for its file",
    run: async (w) => {
      const [a, b] = both(w);
      const change = async (first: Member, second: Member, zone?: string) => {
        w.rewrite(first, withZone(first, zone));
        await writing(w, second, w.up(first, "--change-shared"));
        await refused(w, second, first);
        await w.writes(second);
        w.rewrite(second, withZone(second, zone));
        await w.up(second);
      };
      await change(b, a, "Europe/Oslo");
      await change(a, b);
    },
  },
  "two-names": {
    title: "gamma has another container of the same image, by a name of its own, and changes its setting alone",
    run: async (w) => {
      const c = w.get("gamma");
      if (!c.up) await w.up(c);
      need((await w.users(ANALYTICS)).join() === "gamma", "gamma alone uses analytics");
      need(!(await w.users(EIGHTEEN)).includes("gamma"), "gamma does not use the one named after the image");
      need(w.port(ANALYTICS) !== w.port(EIGHTEEN), "each has a port of its own");
      await w.writes(c);
      const zoned = "timezone" in c.db && c.db.timezone !== undefined;
      w.rewrite(c, withZone(c, zoned ? undefined : "Asia/Tokyo"));
      await w.up(c);
    },
  },
  "no-volume-block": {
    title: "a changed setting of a container with no volume block, shared and not: the rows stay, and a reset deletes them",
    run: async (w) => {
      const [shared, own] = [w.get("bare"), w.get("lone")];
      await bare(w, shared, "unnamed", () => emptied(w, (reset) => reset, [shared]));
      await bare(w, own, "lone", async () => {
        await w.must(own, "reset", "-y", "db");
        own.wrote.emptied();
        // It is awake, and a reset of a project's own container leaves it so.
        await w.must(own, "restart", "api");
      });
    },
  },
  "two-blocks": {
    title: "two blocks of one project for one container, reset: the app of neither sees it before its task",
    run: async (w) => {
      const m = w.get("twin");
      await w.up(m);
      await looping(w, [m], () => emptied(w, (reset) => writing(w, m, reset.then(() => sleep(3_000))), [m]));
      const wrong = await w.check();
      need(wrong.length === 0, wrong.join("\n"));
      await w.down(m);
    },
  },
  "any-image": { title: "containers that are no database, shared by two more projects", once: true, run: others },
  "upgrade-used": {
    title: "a newer doze comes while alpha is connected through the older one: nothing is cut",
    upgrades: true,
    run: async (w) => {
      const [a, b] = both(w);
      const were = await onTheOld(w);
      const pid = w.pid("shared");
      // The first row is what connects it.
      await w.writes(a);
      const unsure = a.wrote.maybe.size;
      await writing(w, a, w.up(b));
      need(a.wrote.maybe.size === unsure, `a write of alpha failed: ${w.lastError}`);
      need(w.pid("shared") === pid, "the shared daemon alpha was connected to was replaced");
      await w.down(a);
      await upAgain(w, were);
    },
  },
  "upgrade-idle": {
    title: "a newer doze comes from both projects in the same instant, with nobody connected: one takes over",
    upgrades: true,
    run: async (w) => {
      const [a, b] = both(w);
      const were = await onTheOld(w);
      await w.down(a);
      await w.sleeps(EIGHTEEN);
      const pid = w.pid("shared");
      const before = w.served("shared");
      await Promise.all([w.up(a), w.up(b)]);
      need(w.pid("shared") !== pid, "the older shared daemon still runs");
      const now = w.served("shared") - before;
      need(now === 1, `${now} new daemons were started, not one`);
      need(!/taken over by a newer doze/.test(w.log("alpha") + w.log("beta")), "a person is shown that it was leaving");
      await upAgain(w, were);
    },
  },
  "off-and-on": {
    title: "alpha's sharing turned off, and on again: each has its own rows, and keeps them",
    run: async (w) => elsewhere(w, w.get("alpha"), { own: w.get("alpha").port + 1000 }),
  },
  "version-and-back": {
    title: "alpha on another version, and back: each has its own rows, and keeps them",
    run: async (w) => elsewhere(w, w.get("alpha"), { shared: IMAGE.seventeen }),
  },
};

/** Every step, in a fixed order. */
export const IN_ORDER = [
  "first", "sleep", "wake-alpha", "wake-beta", "wake-both", "down", "kill-project", "kill-shared", "kill-shared-writing", "port-taken",
  "stop-shared", "kill-engine", "reset-writing", "reset-down", "reset-killed", "volume-gone", "volume-gone-awake", "differs", "change-agreed", "two-names",
  "no-volume-block", "two-blocks", "off-and-on", "version-and-back", "any-image", "upgrade-used", "upgrade-idle",
];

/** What a run in random order picks from, after `first`. */
export const ANY = Object.keys(STEPS).filter((name) => !STEPS[name]?.once);

/** The state of the machine when a step failed: enough to see why without the folder. */
export async function scene(w: World): Promise<string> {
  const tail = (name: string) => w.log(name).split("\n").slice(-25).map((l) => `    ${name}| ${l}`).join("\n");
  const said = await w.shared(EIGHTEEN).catch(String);
  return [`${EIGHTEEN}: ${JSON.stringify(said)}`, ...(await w.doors()), tail("shared"), ...[...w.members.keys()].map(tail)].join("\n");
}
