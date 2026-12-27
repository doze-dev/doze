// The record of who shares what deleted, while the containers' volumes stay: a step of the shared-containers proof. Two
// projects share a Postgres and a Valkey, as Market and shop do. However the record went, the next app that needs them
// brings doze's daemon and both containers back with the same data, for each project, and both are users again.

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { asleep, both as others, need, until } from "./shared-acts";
import { SECRET } from "./shared-stacks";
import { freePorts, listen } from "./shared-port";
import type { World } from "./shared-world";
import { alive, run, say, sleep } from "./sys";

const [POSTGRES, VALKEY] = ["lost-postgres", "lost-valkey"];

const TASK = `
const to = new URL(process.env.DATABASE_URL);
const name = to.pathname.slice(1);
to.pathname = "/postgres";
const server = new Bun.SQL(to.href, { max: 1, connectionTimeout: 20 });
if ((await server\`SELECT 1 FROM pg_database WHERE datname = \${name}\`).length === 0) await server.unsafe('CREATE DATABASE "' + name + '"');
await server.end();
const sql = new Bun.SQL(process.env.DATABASE_URL, { max: 1, connectionTimeout: 20 });
await sql\`CREATE TABLE IF NOT EXISTS rows (id serial PRIMARY KEY)\`;
await sql.end();
`;

/** \`/add\`: one row and one count more, and how many there are of each. */
const APP = `
const sql = new Bun.SQL(process.env.DATABASE_URL, { max: 1, idleTimeout: 1, connectionTimeout: 20 });
Bun.serve({ hostname: "127.0.0.1", port: Number(process.env.PORT), idleTimeout: 120, async fetch() {
  try {
    const cache = new Bun.RedisClient(process.env.CACHE_URL, { autoReconnect: false, connectionTimeout: 20_000 });
    await sql\`INSERT INTO rows DEFAULT VALUES\`;
    const [{ n }] = await sql\`SELECT count(*)::int AS n FROM rows\`;
    const count = Number(await cache.incr("visits"));
    cache.close();
    return Response.json({ rows: n, count });
  } catch (e) { return new Response(String(e), { status: 500 }); }
} });
`;

type Lost = { name: string; dir: string; port: number; adds: number };

function write(p: Lost, number: number): void {
  mkdirSync(p.dir, { recursive: true });
  writeFileSync(join(p.dir, "task.ts"), TASK);
  writeFileSync(join(p.dir, "app.ts"), APP);
  const db = `"postgres://postgres:${SECRET}@\${container.db.address}/${p.name}?sslmode=disable"`;
  writeFileSync(
    join(p.dir, "doze.hcl"),
    `stack = "${p.name}"
defaults {
  names = false
  sleep = "3s"
}
container "db" {
  image       = "postgres:18"
  shared      = true
  shared_name = "${POSTGRES}"
  port        = 5432
  env         = { POSTGRES_PASSWORD = "${SECRET}" }
  ready       = exec("pg_isready -h 127.0.0.1 -U postgres")
  volume "data" { path = "/var/lib/postgresql" }
}
container "cache" {
  image       = "valkey/valkey:9"
  shared      = true
  shared_name = "${VALKEY}"
  port        = 6379
  ready       = exec("valkey-cli ping")
  volume "data" { path = "/data" }
}
task "make" {
  run = "'${process.execPath}' task.ts"
  env = { DATABASE_URL = ${db} }
}
app "api" {
  run   = "'${process.execPath}' app.ts"
  port  = ${p.port}
  after = [task.make]
  env   = { DATABASE_URL = ${db}, CACHE_URL = "redis://\${container.cache.address}/${number}" }
}
`,
  );
}

/** One more of each through the app of `p`, and all that were there before still are. */
async function adds(p: Lost): Promise<void> {
  const end = performance.now() + 120_000;
  let said = "";
  while (performance.now() < end) {
    const r = await fetch(`http://127.0.0.1:${p.port}/`, { signal: AbortSignal.timeout(90_000), keepalive: false }).catch(String);
    if (typeof r !== "string") {
      said = await r.text();
      if (r.ok) {
        p.adds += 1;
        need(said === JSON.stringify({ rows: p.adds, count: p.adds }), `${p.name} should have ${p.adds} of each: ${said}`);
        return;
      }
      // A row that was written and a count that was not would make the next numbers differ.
      need(!/does not exist/.test(said), `${p.name}'s data is not there: ${said}`);
    } else said = r;
    await sleep(500);
  }
  throw new Error(`${p.name} does not answer: ${said}`);
}

/** Each volume of the two, with the mark that doze put on it when it made it. */
async function volumes(w: World): Promise<string> {
  const all = JSON.parse((await w.engine.ask("GET", "/volumes")).text).Volumes as { Name: string; CreatedAt: string; Labels: unknown }[];
  const its = all.filter((v) => v.Name.includes("lost-")).map((v) => JSON.stringify([v.Name, v.CreatedAt, v.Labels]));
  return its.sort().join("\n");
}

async function containersGone(w: World): Promise<void> {
  const all = JSON.parse((await w.engine.ask("GET", "/containers/json?all=1")).text) as { Id: string; Names: string[] }[];
  const its = all.filter((c) => c.Names.some((n) => n.includes("lost-")));
  need(its.length === 2, `two containers: ${JSON.stringify(its)}`);
  for (const c of its) need((await w.engine.ask("DELETE", `/containers/${c.Id}?force=1`)).ok, "a container is removed");
}

/** That daemon ended by `signal`, and its state folder deleted. */
async function lose(w: World, signal: "SIGTERM" | "SIGKILL"): Promise<void> {
  const [pid, state] = [w.pid("shared"), w.state("shared")];
  need(pid !== null && state !== null, "no shared daemon runs");
  if (signal === "SIGTERM") {
    // For an app that is awake its project starts another at once, in the folder that is to go.
    await asleep(w, ["ida", "joe"]);
    process.kill(pid as number, signal);
    await until("the shared daemon is gone", 40, () => !alive(pid as number));
    rmSync(state as string, { recursive: true });
  } else {
    // A project that sees the crash starts another at once: the folder goes first, as the pid file in it says "crashed".
    rmSync(state as string, { recursive: true });
    process.kill(pid as number, signal);
    await until("the shared daemon is gone", 40, () => !alive(pid as number));
  }
  await sleep(3_000);
}

export async function lost(w: World): Promise<void> {
  const [one, two] = (await freePorts(2)) as [number, number];
  const pair: [Lost, Lost] = [
    { name: "ida", dir: join(w.work, "ida"), port: one, adds: 0 },
    { name: "joe", dir: join(w.work, "joe"), port: two, adds: 0 },
  ];
  const [ida, joe] = pair;
  pair.forEach((p, i) => write(p, i + 1));
  // One of them awake would have the daemon back at once, and it is to stay away until one of these two asks.
  for (const p of others(w)) await w.down(p);
  const doze = async (p: Lost, ...argv: string[]) => {
    const r = await run([w.doze, ...argv], { cwd: p.dir, env: w.env, timeoutMs: 180_000 });
    for (const n of ["ida", "joe", "shared"]) {
      const pid = w.pid(n);
      if (pid) w.pids.add(pid);
    }
    need(r.code === 0, `${p.name}: doze ${argv.join(" ")}: ${r.code}: ${r.out}${r.err}`);
  };
  // With the usual ports held the containers get others, which only their projects know once the record is gone.
  const up = async (p: Lost) => {
    const held = [await listen(5432), await listen(6379)];
    try {
      await doze(p, "up");
    } finally {
      for (const h of held) await h?.close();
    }
  };
  const users = () => {
    const record = JSON.parse(readFileSync(join(w.state("shared") as string, "shares.json"), "utf8"));
    return [POSTGRES, VALKEY].map((n) => (record[n]?.projects ?? []).map((p: { name: string }) => p.name).sort().join("+")).join(" ");
  };
  await up(ida);
  await up(joe);
  for (const p of pair) await adds(p);
  const [made, both] = [await volumes(w), users()];
  need(both === "ida+joe ida+joe", `both use both: ${both}`);
  const ways: [string, () => Promise<void>][] = [
    ["both run, and one asks after the other", async () => {
      await lose(w, "SIGTERM");
      need(w.pid("shared") === null, "it came back though nobody asked");
      await adds(ida);
      await adds(joe);
    }],
    ["both run, and ask in the same instant", async () => {
      await lose(w, "SIGTERM");
      await Promise.all(pair.map(adds));
    }],
    ["both are down, and come up again", async () => {
      for (const p of pair) await doze(p, "down");
      await lose(w, "SIGTERM");
      await up(joe);
      await adds(joe);
      await up(ida);
      await adds(ida);
    }],
    ["killed, with its folder already gone", async () => {
      await lose(w, "SIGKILL");
      await Promise.all(pair.map(adds));
    }],
    ["the containers deleted as well", async () => {
      await lose(w, "SIGTERM");
      await containersGone(w);
      await adds(joe);
      await adds(ida);
    }],
  ];
  for (const [what, way] of ways) {
    const from = performance.now();
    await way();
    for (const p of pair) await adds(p);
    need((await volumes(w)) === made, `the volumes are others: ${await volumes(w)}\nnot\n${made}`);
    await until("both are users again", 20, () => users() === both);
    say(`    ${what}: same data, same volumes, both use it (${((performance.now() - from) / 1000).toFixed(1)}s)`);
    w.remember();
  }
  for (const p of pair) await doze(p, "down");
  for (const p of others(w)) await w.up(p);
}
