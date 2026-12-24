// A project's setup: nobody else gets into its database meanwhile, and nobody else's work stops it.
import { check, sleep } from "./engine";
import type { Server } from "./postgres-server";

/** Another project's app that tries a new database all the time, from inside the server, where a connection is fast. */
function knocking(database: string): string {
  return `end=$(($(date +%s) + 8)); while [ $(date +%s) -lt $end ]; do
    psql -qXAt -h 127.0.0.1 -U cube -d ${database} -c "select 'IN'" -c 'select pg_sleep(2)' -c 'select total()' 2>/dev/null && break
  done; true`;
}

/** A database is nobody's but its project's from the moment it is there. */
async function newDatabases(s: Server): Promise<void> {
  await s.run(s.setup, "cube");
  let entered = "";
  for (let i = 0; i < 5; i++) {
    const db = `new${i}`;
    const tries = Array.from({ length: 8 }, () => s.shell(knocking(db)));
    await sleep(700);
    const made = await s.run(s.setup, db);
    if (!made.ok) check(`setup of ${db}`, false, made.out);
    await s.as(db, `${db}pw`, db, "create table priv (x text)", "insert into priv values ('ROWS')",
      "create function total() returns text security definer language sql as 'select x from priv'");
    entered += (await Promise.all(tries)).map((t) => t.out).join(" ").trim();
    await s.run(s.remove, db);
  }
  check("nobody gets into a database while it is made", !entered, entered);
}

/** An open transaction in one project's database: another's setup waits for a while, not for ever, and then the next goes. */
async function openTransaction(s: Server): Promise<void> {
  for (const n of ["busy", "cube"]) await s.run(s.setup, n);
  // What a setup of the project itself changes, held by the project.
  const held = s.client("busy", "busypw", "busy");
  const over = Promise.withResolvers<void>();
  const inside = Promise.withResolvers<void>();
  const sql = s.makesUsers ? "create role fresh" : "alter database busy connection limit 50";
  const work = held.begin(async (t) => {
    await t.unsafe(sql);
    inside.resolve();
    await over.promise;
  });
  await inside.promise;
  const name = s.makesUsers ? "fresh" : "busy";
  const start = Date.now();
  const [blocked, third] = await Promise.all([s.run(`timeout 40 sh -c '${s.setup.replaceAll("'", "'\\''")}'`, name), sleep(500).then(() => s.run(s.setup, "third"))]);
  const took = Date.now() - start;
  check(`setup of ${name} beside an open "${sql}" ends by itself`, took < 30_000, `${took} ms, ${blocked.out}`);
  check("and another project's setup gets its turn", third.ok, third.out);
  over.resolve();
  await work;
  await held.close();
  if (s.makesUsers) await s.as("busy", "busypw", "busy", "drop role fresh");
  const later = await s.run(s.setup, name);
  check("it is set up once that is over", later.ok, later.out);
  for (const n of ["third", "fresh", "busy"]) await s.run(s.remove, n);
}

export async function comings(s: Server): Promise<void> {
  await newDatabases(s);
  await openTransaction(s);
}
