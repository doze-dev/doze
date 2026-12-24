// The files of the shared-containers proof: the projects that use the shared Postgres, and the small app each runs.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The app: `POST /write?id=…` adds a row, `GET /rows` reads them all, each with a pool that lives as long as it. */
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
      return Response.json({ rows: rows.map((r) => r.id), runs: n });
    } catch (e) {
      return new Response(String(e), { status: 500 });
    }
  },
});
`;

/** The migration. It counts its own runs, so one that ran again on data it had already made is seen. */
const MIGRATE = `
const sql = new Bun.SQL(process.env.DATABASE_URL, { max: 1, connectionTimeout: 20 });
await sql.begin(async (tx) => {
  await tx\`CREATE TABLE IF NOT EXISTS rows (id text PRIMARY KEY, wrote_by text NOT NULL)\`;
  await tx\`CREATE TABLE IF NOT EXISTS runs (at timestamptz NOT NULL DEFAULT clock_timestamp())\`;
  await tx\`INSERT INTO runs DEFAULT VALUES\`;
});
await sql.end();
`;

/** How a project gets its database. */
export type Database =
  | { shared: string }
  /** A container of its own, on this port. */
  | { own: number };

export type Project = { name: string; dir: string; port: number };

export function writeProject(p: Project, db: Database): void {
  mkdirSync(p.dir, { recursive: true });
  writeFileSync(join(p.dir, "app.ts"), APP);
  writeFileSync(join(p.dir, "migrate.ts"), MIGRATE);
  writeFileSync(join(p.dir, "doze.hcl"), projectHcl(p, db));
}

function projectHcl(p: Project, db: Database): string {
  const block =
    "shared" in db
      ? `container "db" {
  image  = "${db.shared}"
  shared = true
}`
      : `container "db" {
  image = "postgres:18"
  port  = ${db.own}
  env   = { POSTGRES_PASSWORD = "own", PGPORT = "${db.own}" }
  ready = exec("pg_isready -h 127.0.0.1 -U postgres")
  url   = "postgres://postgres:own@$HOST:$PORT/postgres?sslmode=disable"
  volume "data" { path = "/var/lib/postgresql" }
}`;
  return `stack = "${p.name}"

defaults {
  names = false
  sleep = "3s"
}

${block}

task "migrate" {
  run = "'${process.execPath}' migrate.ts"
  env = { DATABASE_URL = container.db.url }
}

app "api" {
  run   = "'${process.execPath}' app.ts"
  port  = ${p.port}
  after = [task.migrate]
  env   = { DATABASE_URL = container.db.url, ME = "${p.name}" }
}
`;
}
