// The steps of the shared-containers proof: what happens to two or three projects that share one Postgres, each one
// failure or one ordinary thing. After each, `World.check` has every project read back what it wrote. A step leaves
// every project it touched up again, so any order of them is a run.

import type { Member, World } from "./shared-world";
import { Written } from "./shared-model";
import type { Database } from "./shared-stacks";
import { listen, type Listening } from "./shared-port";
import { alive, say, sleep } from "./sys";

/** The shared containers, by image as a project asks for one, and by the name doze gives it. */
export const IMAGE = { eighteen: "postgres:18", seventeen: "postgres:17" };
export const EIGHTEEN = "postgres-18";
export const SEVENTEEN = "postgres-17";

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
      await w.write(m);
      sent += 1;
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

async function reset(w: World, who: Member, other: Member): Promise<void> {
  let failed: unknown;
  const job = (async () => {
    await w.must(who, "reset", "db", "-y");
    who.wrote.emptied();
  })().catch((e) => {
    failed = e;
  });
  await writing(w, other, job);
  if (failed) throw failed;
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
      need(w.served("shared") === 1, `the shared daemon served ${w.served("shared")} times, not once`);
      const now = await w.shared(EIGHTEEN);
      need(now?.used_by.sort().join() === "alpha,beta", `both have a part: ${JSON.stringify(now)}`);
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
      need((await w.shared(EIGHTEEN))?.used_by.includes("alpha") === true, "alpha keeps its part");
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
  "reset-alpha": {
    title: "alpha's part reset while beta writes",
    run: async (w) => reset(w, w.get("alpha"), w.get("beta")),
  },
  "reset-beta": {
    title: "beta's part reset while alpha writes",
    run: async (w) => reset(w, w.get("beta"), w.get("alpha")),
  },
  "reset-both": {
    title: "both parts reset in the same instant",
    run: async (w) => {
      const all = both(w).map(async (m) => {
        await w.must(m, "reset", "db", "-y");
        m.wrote.emptied();
      });
      await Promise.all(all);
    },
  },
  "reset-all": {
    title: "everything in the shared container deleted: its volume removed under it",
    run: async (w) => {
      // `doze containers reset` is another branch's; what it leaves is this: the container and its volume gone.
      const [a, b] = both(w);
      const pid = w.pid("shared") as number;
      await w.down(a);
      await w.down(b);
      process.kill(pid, "SIGTERM");
      await until("the shared daemon is gone", 40, () => !alive(pid));
      const all = JSON.parse((await w.engine.ask("GET", "/containers/json?all=1")).text) as { Id: string; Names: string[] }[];
      const mine = all.filter((c) => c.Names.some((n) => n.includes(EIGHTEEN)));
      need(mine.length === 1, `one container is ${EIGHTEEN}: ${JSON.stringify(all.map((c) => c.Names))}`);
      need((await w.engine.ask("DELETE", `/containers/${mine[0]?.Id}?force=1`)).ok, "the container is removed");
      const volumes = JSON.parse((await w.engine.ask("GET", "/volumes")).text).Volumes as { Name: string }[];
      const its = volumes.filter((v) => v.Name.includes(EIGHTEEN));
      need(its.length === 1, `one volume is ${EIGHTEEN}'s: ${JSON.stringify(volumes)}`);
      need((await w.engine.ask("DELETE", `/volumes/${its[0]?.Name}`)).ok, "the volume is removed");
      for (const m of [a, b]) m.wrote.emptied();
      await Promise.all([w.up(a), w.up(b)]);
    },
  },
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
  third: {
    title: "a third project joins with another version while both write",
    once: true,
    run: async (w) => {
      const [a, b] = both(w);
      const c = w.get("gamma");
      await writing(w, a, writing(w, b, w.up(c)));
      need((await w.shared(SEVENTEEN))?.used_by.join() === "gamma", "gamma alone has a part of 17");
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

/** The order that ends DESIGN-2 §8. */
export const IN_ORDER = [
  "first", "sleep", "wake-alpha", "wake-beta", "wake-both", "down", "kill-project", "kill-shared", "kill-shared-writing", "port-taken",
  "stop-shared", "kill-engine", "reset-alpha", "reset-beta", "reset-both", "reset-all", "third", "off-and-on", "version-and-back",
  "upgrade-used", "upgrade-idle",
];

/** What a run in random order picks from, after `first`. */
export const ANY = Object.keys(STEPS).filter((name) => !STEPS[name]?.once);

/** The state of the machine when a step failed: enough to see why without the folder. */
export async function scene(w: World): Promise<string> {
  const tail = (name: string) => w.log(name).split("\n").slice(-25).map((l) => `    ${name}| ${l}`).join("\n");
  const said = await w.shared(EIGHTEEN).catch(String);
  return [`${EIGHTEEN}: ${JSON.stringify(said)}`, ...(await w.doors()), tail("shared"), ...[...w.members.keys()].map(tail)].join("\n");
}
