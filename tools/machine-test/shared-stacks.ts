// The files of the shared-containers proof: the shared Postgres, the projects that use it, and the small app each runs.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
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

// The one place that knows how doze.hcl asks for a shared container: \`use\` until \`shared = true\` lands.
function projectHcl(p: Project, db: Database): string {
  const [block, url] =
    "shared" in db
      ? [`use "db" {\n  container = "${db.shared}"\n}`, "use.db.url"]
      : [
          `container "db" {
  image = "postgres:18"
  port  = ${db.own}
  env   = { POSTGRES_PASSWORD = "own", PGPORT = "${db.own}" }
  ready = exec("pg_isready -h 127.0.0.1 -U postgres")
  url   = "postgres://postgres:own@$HOST:$PORT/postgres?sslmode=disable"
  volume "data" { path = "/var/lib/postgresql" }
}`,
          "container.db.url",
        ];
  return `stack = "${p.name}"

defaults {
  names = false
  sleep = "3s"
}

${block}

task "migrate" {
  run = "'${process.execPath}' migrate.ts"
  env = { DATABASE_URL = ${url} }
}

app "api" {
  run   = "'${process.execPath}' app.ts"
  port  = ${p.port}
  after = [task.migrate]
  env   = { DATABASE_URL = ${url}, ME = "${p.name}" }
}
`;
}

/** The shared containers, from the text doze's recipe is cut from, each on a port that was free. */
export function writeShared(repo: string, home: string, ports: Record<string, number>): void {
  const recipe = readFileSync(join(repo, "crates/doze-config/testdata/shared/doze.hcl"), "utf8");
  const from = recipe.indexOf('container "postgres"');
  const to = recipe.indexOf('container "valkey"');
  if (from < 0 || to < 0) throw new Error("testdata/shared/doze.hcl is not the text this proof knows");
  const blocks = Object.entries(ports).map(([image, port]) => {
    const [, tag] = image.split(":");
    const block = recipe
      .slice(from, to)
      .replace('container "postgres"', `container "postgres-${tag}"`)
      .replace(/image = .*/, `image = "${image}"`)
      .replace(/port {2}= 5432/, `port  = ${port}`)
      .replace(/env {3}= .*/, `env   = { POSTGRES_PASSWORD = "postgres", PGPORT = "${port}" }`);
    // Before 18 the image keeps its data one folder further in.
    return Number(tag) < 18 ? block.replace('path = "/var/lib/postgresql"', 'path = "/var/lib/postgresql/data"') : block;
  });
  const dir = join(home, "shared");
  mkdirSync(dir, { recursive: true });
  const head = `stack = "shared"\n\ndefaults {\n  names = false\n  sleep = "4s"\n}\n\n`;
  writeFileSync(join(dir, "doze.hcl"), head + blocks.join("\n"));
}
