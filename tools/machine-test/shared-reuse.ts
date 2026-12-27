// What a machine has after its projects sleep, wake, stop, start and are killed: the same containers, volumes, networks,
// processes and folders as before. A step of the shared-containers proof.

import { readdirSync } from "node:fs";
import { join } from "node:path";
import { both, need, until } from "./shared-acts";
import type { World } from "./shared-world";
import { alive, run, say, sleep } from "./sys";

/** The names of all there is; `orphans` are processes whose parent is 1, the daemons left out. */
type Kept = { containers: string[]; volumes: string[]; networks: string[]; processes: string[]; orphans: string[]; folders: string[] };

/** The processes of this run, told by the home in their environment. A Mac and Linux show it to their owner. */
async function processes(w: World): Promise<{ pid: number; orphan: boolean; what: string }[]> {
  const r = await run(["ps", ...(process.platform === "darwin" ? ["-axwwE"] : ["axwwe"]), "-o", "pid=,ppid=,command="]);
  return r.out.split("\n").filter((l) => l.includes(`DOZE_HOME=${w.home}`)).flatMap((l) => {
    const [pid, parent, ...words] = l.trim().split(/\s+/);
    const what = words.slice(0, 5).join(" ");
    // What this proof itself starts to look or to press a button.
    return !what.includes(" shot ") && !what.includes(" said ") && Number(parent) !== process.pid ? [{ pid: Number(pid), orphan: parent === "1", what }] : [];
  });
}

async function look(w: World): Promise<Kept> {
  const list = async (path: string) => JSON.parse((await w.engine.ask("GET", path)).text);
  const all = await processes(w);
  return {
    containers: ((await list("/containers/json?all=1")) as { Id: string }[]).map((c) => c.Id).sort(),
    volumes: ((await list("/volumes")).Volumes as { Name: string }[]).map((v) => v.Name).sort(),
    networks: ((await list("/networks")) as { Id: string }[]).map((n) => n.Id).sort(),
    processes: all.map((p) => p.what).sort(),
    // Not the daemons: one that a project's daemon started has that for a parent, until it ends.
    orphans: all.filter((p) => p.orphan && !p.what.includes("__daemon")).map((p) => p.what).sort(),
    folders: readdirSync(join(w.home, "projects")).sort(),
  };
}

const KINDS = ["containers", "volumes", "networks", "processes", "orphans", "folders"] as const;

/** The app open on this home for `seconds`, with its window off the screen. */
async function appOpen(w: World, seconds: number): Promise<void> {
  const r = await run([w.app, "shot", "--home", w.home, "--screen", "machine", "--mode", "light", "--size", "1200x900", "--wait", String(seconds * 1000), "--out", join(w.work, "app.png")], { env: w.env, timeoutMs: (seconds + 90) * 1000 });
  need(r.code === 0, `the app did not open: ${r.err.slice(-300)}`);
}

export async function reused(w: World): Promise<void> {
  const [a, b] = both(w);
  const awake = async () => {
    await Promise.all([w.writes(a), w.writes(b)]);
  };
  const kill = async (name: string) => {
    const pid = w.pid(name);
    need(pid !== null, `${name}'s daemon runs`);
    process.kill(pid as number, "SIGKILL");
    await until("it is gone", 10, () => !alive(pid as number));
  };
  const row = (what: string, k: Kept) => say(`    | ${what.padEnd(44)} | ${KINDS.map((n) => String(k[n].length).padStart(n.length)).join(" | ")} |`);
  await awake();
  const first = await look(w);
  say(`    | ${"after".padEnd(44)} | ${KINDS.join(" | ")} |`);
  row("the start", first);
  /** `act`, then no more of anything than at the start, and the same containers, volumes, networks and folders. */
  const after = async (what: string, act: () => Promise<void>) => {
    await act();
    const now = await look(w);
    row(what, now);
    for (const n of ["containers", "volumes", "networks", "folders"] as const) need(now[n].join() === first[n].join(), `${what}: other ${n}: ${now[n]}, not ${first[n]}`);
    for (const n of ["processes", "orphans"] as const) need(now[n].length <= first[n].length, `${what}: more ${n}:\n${now[n].join("\n")}\nnot\n${first[n].join("\n")}`);
  };
  await after("sleep", async () => {
    await sleep(6_000);
    await w.sleeps("postgres-18");
  });
  await after("wake", awake);
  await after("down of both", async () => {
    await w.down(a);
    await w.down(b);
  });
  await after("up of both", async () => {
    await w.up(a);
    await w.up(b);
    await awake();
  });
  if (w.app) {
    await after("the app opened, closed and opened again", async () => {
      await appOpen(w, 5);
      await appOpen(w, 5);
      await awake();
    });
  }
  await after("a project's daemon killed, and up again", async () => {
    await kill(a.name);
    await w.up(a);
    await awake();
  });
  await after("the shared daemon killed, and back by itself", async () => {
    await kill("shared");
    await until("it is back", 60, () => w.pid("shared") !== null);
    await awake();
  });
  await after("the engine killed, and started again", async () => {
    await w.engine.kill();
    await sleep(1_000);
    await w.engine.start();
    await awake();
  });
  if (w.app) {
    await after("a daemon killed, nobody starts it, the app open", async () => {
      await awake();
      await kill(a.name);
      // The engine runs with no parent, and so does what holds each container: those are no daemon's.
      const strays = async () => (await processes(w)).filter((p) => p.orphan && !["__daemon", "__container", "containerd"].some((n) => p.what.includes(n)));
      const left = await strays();
      need(left.length > 0, "the killed daemon left its app running");
      say(`      it left ${left.length} running with no daemon`);
      await appOpen(w, 45);
      need((await strays()).length === 0, `the app left ${JSON.stringify(await strays())}`);
    });
    await w.up(a);
  }
}
