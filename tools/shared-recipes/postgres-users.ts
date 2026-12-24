// What goes wrong between projects that may create users of their own. Nothing here is tried with --no-users.
import { check } from "./engine";
import type { Server } from "./postgres-server";

/** Two projects with the usual start script: the second finds the first's user, and takes it for its own. */
async function sameScript(s: Server): Promise<void> {
  for (const n of ["red", "blue"]) {
    await s.run(s.setup, n);
    const r = await s.as(n, `${n}pw`, n,
      "do $$ begin if not exists (select from pg_roles where rolname = 'app') then create role app login password 'app'; end if; end $$",
      `grant connect on database ${n} to app`, "grant usage, create on schema public to app");
    check(`${n}'s start script runs`, r.ok, r.out);
  }
  const wrote = await s.as("app", "app", "blue", "create table orders (id int)", "insert into orders values (1), (2)");
  check("blue's app writes", wrote.ok, wrote.out);
  await s.as("red", "redpw", "red", "alter role app password 'mine'");
  const read = await s.as("app", "mine", "blue", "select count(*) from orders");
  check("red's user does not read blue's rows", read.out !== "2", read.out);
  await s.run(s.remove, "red");
  const kept = await s.as("app", "app", "blue", "select 1");
  check("blue's app still signs in when red is gone", kept.ok, kept.out);
  await s.run(s.remove, "blue");
  await s.root("drop role if exists app");
}

/** A user whose maker was deleted outlives its project. */
async function nobodys(s: Server): Promise<void> {
  await s.run(s.setup, "red");
  await s.as("red", "redpw", "red", "create role adm login createrole password 'adm'", "grant connect on database red to adm");
  await s.as("adm", "adm", "red", "create role rep login createrole password 'rep'");
  await s.as("red", "redpw", "red", "grant connect on database red to rep", "revoke connect on database red from adm", "drop role adm");
  await s.run(s.remove, "red");
  const left = await s.root("select count(*) from pg_roles where rolname = 'rep'");
  check("no user outlives the project that made its maker", left === "0", left);
  for (const d of ["blue", "postgres", "template1"]) {
    const r = await s.as("rep", "rep", d, "select 1");
    check(`and it does not get into ${d}`, !r.ok, r.out);
  }
  await s.root("drop role if exists rep");
}

export async function users(s: Server): Promise<void> {
  await sameScript(s);
  await nobodys(s);
}
