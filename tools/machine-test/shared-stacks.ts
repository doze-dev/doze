// The files of the shared-containers proof: the projects, and the small app each runs. Every project makes its own database
// in a container it shares, with a task, as a person would: doze has no hand in what is inside.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The value of the containers' environment: looked for in everything doze writes and says. */
export const SECRET = `proof-${crypto.randomUUID().slice(0, 13)}`;

/** The app: `POST /write?id=…` adds a row, `GET /rows` reads them all. A connection that is cut is made again at once,
 * for as long as it lives. */
const APP = `
const sql = new Bun.SQL(process.env.DATABASE_URL, { max: 2, idleTimeout: 1, connectionTimeout: 20 });
Bun.serve({
  hostname: "127.0.0.1",
  port: Number(process.env.PORT),
  idleTimeout: 60,
  async fetch(req) {
    const u = new URL(req.url);
    try {
      if (u.pathname === "/write") {
        await sql\`INSERT INTO rows (id, wrote_by) VALUES (\${u.searchParams.get("id")}, \${process.env.ME})\`;
        return new Response("ok");
      }
      const rows = await sql\`SELECT id FROM rows ORDER BY id\`;
      const [{ n }] = await sql\`SELECT count(*)::int AS n FROM runs\`;
      const [seeds] = await sql\`SELECT count(*)::int AS n FROM seeds\`;
      return Response.json({ rows: rows.map((r) => r.id), runs: n, seeds: seeds.n });
    } catch (e) {
      return new Response(String(e), { status: 500 });
    }
  },
});
`;

/** Between two tries of whoever tries without end, after a failure too, in ms: each may take a local port of this machine
 * for 30 s, and it has 16,000 for everybody. */
export const PAUSE = 50;

/** An app that never lets go: it signs in again and again, and writes down each time that its database is not there or is
 * empty. Its project's task makes both before it starts, so it may never see that. */
const LOOP = `
import { appendFileSync } from "node:fs";
Bun.serve({ hostname: "127.0.0.1", port: Number(process.env.PORT), fetch: () => new Response("ok") });
let n = 0;
for (;;) {
  const sql = new Bun.SQL(process.env.DATABASE_URL, { max: 1, connectionTimeout: 5 });
  try {
    await sql\`SELECT count(*) FROM rows\`;
    if (++n % 10 === 0) appendFileSync("loop.ok", ".");
  } catch (e) {
    if (/does not exist/.test(String(e))) appendFileSync("loop.early", new Date().toISOString() + " " + e + "\\n");
  }
  await sql.end().catch(() => {});
  await Bun.sleep(${PAUSE});
}
`;

/** The task: the project's own database and tables, made when they are not there. It counts its own runs, so one that ran
 * again on data it had already made is seen. */
const MIGRATE = `
const to = new URL(process.env.DATABASE_URL);
const name = to.pathname.slice(1);
to.pathname = "/postgres";
const server = new Bun.SQL(to.href, { max: 1, connectionTimeout: 20 });
if ((await server\`SELECT 1 FROM pg_database WHERE datname = \${name}\`).length === 0) await server.unsafe('CREATE DATABASE "' + name + '"');
await server.end();
const sql = new Bun.SQL(process.env.DATABASE_URL, { max: 1, connectionTimeout: 20 });
await sql.begin(async (tx) => {
  await tx\`CREATE TABLE IF NOT EXISTS rows (id text PRIMARY KEY, wrote_by text NOT NULL)\`;
  await tx\`CREATE TABLE IF NOT EXISTS runs (at timestamptz NOT NULL DEFAULT clock_timestamp())\`;
  await tx\`CREATE TABLE IF NOT EXISTS seeds (at timestamptz NOT NULL DEFAULT clock_timestamp())\`;
  await tx\`INSERT INTO runs DEFAULT VALUES\`;
});
await sql.end();
if (process.env.TELLS) await Bun.write(process.env.TELLS, process.env.DATABASE_URL);
`;

/** The task behind the first: doze.hcl does not say that it needs the database, only that it comes after the one that does.
 * It counts its runs as that one does. */
const SEED = `
const sql = new Bun.SQL(await Bun.file("database.url").text(), { max: 1, connectionTimeout: 20 });
await sql\`INSERT INTO seeds DEFAULT VALUES\`;
await sql.end();
`;

/** How a project gets its database. */
export type Database =
  | ({ shared: string; /** `shared_name`, when it is not the image's own. */ as?: string; /** A second block for the same one. */ twice?: boolean } & Settings)
  /** A container of its own, on this port. */
  | ({ own: number } & Settings);

type Settings = { /** One more setting. */ timezone?: string; /** No volume block: its data is in the image's unnamed one. */ bare?: boolean; /** It takes connections for seconds before it counts as ready, which is past its time. */ late?: boolean; /** The volume block's name, when it is not `data`. */ volume?: string; /** The project's database in it, when it is not called as the project. */ database?: string };

export type Project = { name: string; dir: string; port: number };

/** The name of the shared container `db` is, as doze makes it (docs/shared-containers.md). */
export function shareName(db: Database): string | null {
  if (!("shared" in db)) return null;
  return db.as ?? (db.shared.split("/").pop() as string).replace(":", "-");
}

export function writeProject(p: Project, db: Database): void {
  mkdirSync(p.dir, { recursive: true });
  writeFileSync(join(p.dir, "app.ts"), APP);
  writeFileSync(join(p.dir, "loop.ts"), LOOP);
  writeFileSync(join(p.dir, "migrate.ts"), MIGRATE);
  writeFileSync(join(p.dir, "seed.ts"), SEED);
  writeFileSync(join(p.dir, "doze.hcl"), projectHcl(p, db));
}

function container(block: string, db: Database): string {
  const [image, port] = "shared" in db ? [db.shared, 5432] : ["postgres:18", db.own];
  const lines = [`  image = "${image}"`, `  port  = ${port}`];
  if ("shared" in db) lines.push("  shared = true");
  if ("shared" in db && db.as) lines.push(`  shared_name = "${db.as}"`);
  const env = [`POSTGRES_PASSWORD = "${SECRET}"`, `PGPORT = "${port}"`];
  if (db.timezone) env.push(`TZ = "${db.timezone}"`);
  if (!db.bare) lines.push(`  volume "${db.volume ?? "data"}" { path = "/var/lib/postgresql" }`);
  return `container "${block}" {
${lines.join("\n")}
  env   = { ${env.join(", ")} }
${ready(db)}
}`;
}

function ready(db: Database): string {
  const asks = "pg_isready -h 127.0.0.1 -U postgres";
  // It fails for as long as the server is younger than that: a check that only takes long is waited for.
  const old = "test $(( $(date +%s) - $(sed -n 3p $PGDATA/postmaster.pid) )) -ge 6";
  return db.late ? `  ready = exec("sh -c '${asks} && ${old}'")\n  ready_timeout = "1s"` : `  ready = exec("${asks}")`;
}

function projectHcl(p: Project, db: Database): string {
  const at = (block: string, name: string) => `"postgres://postgres:${SECRET}@\${container.${block}.address}/${name}?sslmode=disable"`;
  const url = at("db", db.database ?? p.name);
  // The second block has a database, a task and an app of its own.
  const twice = "shared" in db && db.twice;
  const again = `
${container("again", db)}

task "migrate_again" {
  run = "'${process.execPath}' migrate.ts"
  env = { DATABASE_URL = ${at("again", `${p.name}_again`)} }
}
`;
  const [task, its] = twice ? ["migrate_again", at("again", `${p.name}_again`)] : ["migrate", url];
  return `stack = "${p.name}"

defaults {
  names = false
  sleep = "3s"
}

${container("db", db)}
${twice ? again : ""}
task "migrate" {
  run = "'${process.execPath}' migrate.ts"
  env = { DATABASE_URL = ${url}, TELLS = "database.url" }
}

task "seed" {
  run   = "'${process.execPath}' seed.ts"
  after = [task.migrate]
}

app "api" {
  run   = "'${process.execPath}' app.ts"
  port  = ${p.port}
  after = [task.seed]
  env   = { DATABASE_URL = ${url}, ME = "${p.name}" }
}

app "loop" {
  run   = "'${process.execPath}' loop.ts"
  port  = ${p.port + 2000}
  sleep = "never"
  after = [task.${task}]
  env   = { DATABASE_URL = ${its} }
}
`;
}
