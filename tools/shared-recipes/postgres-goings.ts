// A project's removal: whatever the others do or set, it ends well, and what the project left as a guest is its host's to
// use and delete, and nobody else's.
import { check, sleep } from "./engine";
import type { Server } from "./postgres-server";

/** Everything a guest can own. */
const EVERYTHING = `create schema sg; grant usage on schema sg to public;
  create extension hstore schema sg; create extension citext schema sg;
  create table sg.p (a int primary key, b sg.citext) partition by range (a);
  create table sg.p1 partition of sg.p for values from (0) to (9); insert into sg.p values (1, 'left');
  create sequence sg.sq; create materialized view sg.mv as select * from sg.p;
  create type sg.e as enum ('a'); create domain sg.d as text;
  create function sg.f() returns text security definer language sql as $$ select x from public.msecret $$;
  create procedure sg.pr() language sql as 'select 1';
  create aggregate sg.ag (int) (sfunc = int4pl, stype = int);
  create operator sg.<+> (leftarg = int, rightarg = int, function = int4pl);
  create text search configuration sg.ts (copy = simple); create text search dictionary sg.td (template = simple);
  create collation sg.co (locale = 'C'); create statistics sg.st on a, b from sg.p;
  create view sg.v as select x from public.msecret; grant select on sg.v, sg.p to public;
  select lo_from_bytea(4242, 'x'); create publication pub for table sg.p1;
  alter default privileges grant select on tables to public;
  alter default privileges in schema sg grant execute on functions to cube;
  create rule ru as on insert to sg.p1 do also select 1`;

async function make(s: Server, ...names: string[]): Promise<void> {
  for (const n of names) {
    const r = await s.run(s.setup, n);
    if (!r.ok) check(`setup of ${n}`, false, r.out);
  }
}

/** The databases that `role` has anything in. */
function databases(role: string): string {
  return `select coalesce(string_agg(distinct coalesce(datname, 'all'), ' '), '') from pg_shdepend s left join pg_database d on d.oid = s.dbid
    where refclassid = 'pg_authid'::regclass and refobjid = (select oid from pg_roles where rolname = '${role}')`;
}

/** guest leaves things with two hosts. */
async function leftovers(s: Server): Promise<void> {
  await make(s, "host", "host2", "guest", "cube");
  for (const h of ["host", "host2"]) {
    const r = await s.as(h, `${h}pw`, h, "create table msecret (x text)", "insert into msecret values ('MS')",
      `grant connect, create on database ${h} to guest`, `grant connect on database ${h} to cube`);
    check(`${h} invites guest and cube`, r.ok, r.out);
    const e = await s.as("guest", "guestpw", h, ...EVERYTHING.split(";").map((q) => q.trim()));
    check(`guest makes everything in ${h}`, e.ok, e.out);
  }
  const gone = await s.run(s.remove, "guest");
  check("guest is removed", gone.ok && !gone.out, gone.out);

  const owner = (h: string) => s.root("select nspowner::regrole from pg_namespace where nspname = 'sg'", h);
  const heirs = [await owner("host"), await owner("host2")];
  check("each host has an heir of its own", heirs[0] !== heirs[1] && heirs.every((h) => h.startsWith("doze_left_")), heirs.join(" "));
  for (const [i, h] of ["host", "host2"].entries()) {
    const heir = heirs[i] ?? "";
    const where = await s.root(databases(heir));
    check(`${h}'s heir has nothing in another database`, where === h, where);
    const member = await s.root(`select coalesce(string_agg(member::regrole || ' ' || admin_option, ','), '') from pg_auth_members
      where roleid = (select oid from pg_roles where rolname = '${heir}')`);
    check("and only its host is in it, without giving it on", member === `${h} false`, member);
    const of = await s.root(`select count(*) from pg_auth_members where member = (select oid from pg_roles where rolname = '${heir}')`);
    check("and it is in nothing", of === "0", of);
    const other = heirs[1 - i] ?? "";
    const pw = `${h}pw`;
    for (const sql of [`set role "${other}"`, `grant "${heir}" to cube`, `grant "${other}" to ${h}`, `alter role "${heir}" login password 'x'`,
      `drop role "${heir}"`, `reassign owned by "${other}" to ${h}`]) {
      const r = await s.as(h, pw, h, sql);
      check(`${h}: ${sql.replaceAll(heir, "its heir").replaceAll(other, "the other's")}`, !r.ok, r.out);
    }
    for (const sql of ["select sg.f()", "select * from sg.v", "select * from msecret", `set role "${heir}"`, "drop table sg.p"]) {
      const r = await s.as("cube", "cubepw", h, sql);
      check(`cube in ${h}: ${sql.replaceAll(heir, "its heir")}`, !r.ok && !r.out.includes("MS"), r.out);
    }
    const uses = await s.as(h, pw, h, "select b from sg.p", "insert into sg.p values (2, 'mine')", "alter table sg.p add c int", "create table sg.new (x int)");
    check(`${h} reads and changes what guest left`, uses.ok && uses.out.startsWith("left"), uses.out);
  }
  // The guest comes back: another one, which has nothing there.
  await make(s, "guest");
  const back = await s.as("guest", "guestpw", "host", "select 1");
  check("a new project of guest's name does not get in", !back.ok, back.out);
  const clean = await s.as("host", "hostpw", "host", "drop publication pub", "select lo_unlink(4242)", "drop schema sg cascade");
  check("host deletes what guest left", clean.ok, clean.out);
  const hosts = await s.run(s.remove, "host2");
  check("host2 is removed with what is left in it", hosts.ok && !hosts.out, hosts.out);
  const mine = await s.as("host", "hostpw", "host", "select x from msecret");
  check("host's own rows are there", mine.out === "MS", mine.out);
  for (const n of ["host", "guest", "cube"]) await s.run(s.remove, n);
  await noHeirs(s);
}

async function noHeirs(s: Server): Promise<void> {
  const left = await s.root("select coalesce(string_agg(rolname, ' '), '') from pg_roles where rolname ~ '^doze_left_'");
  check("no heir is left when nothing is", left === "", left);
}

/** Every setting that a project may give its database, one after another, against the removal of its guest. */
async function settings(s: Server): Promise<void> {
  await make(s, "host");
  const list = `select name || '=' || case vartype when 'bool' then (case setting when 'on' then 'off' else 'on' end) when 'enum' then enumvals[1]
    when 'integer' then coalesce(nullif(min_val, '-1'), '0') when 'real' then min_val else 'zz_nope' end from pg_settings where context = 'user'`;
  const more = ["role=host", "session_authorization=host", "local_preload_libraries=nope", "client_encoding=SJIS", "search_path=public",
    "default_transaction_isolation=serializable", "statement_timeout=1", "lock_timeout=1", "transaction_timeout=1", "idle_session_timeout=1"];
  const loop = `printf '%s' "$2" >/tmp/remove.sh; psql -qXAt -U postgres -c "$1" >/tmp/list; for m in ${more.join(" ")}; do echo $m; done >>/tmp/list
    n=0; while IFS== read -r key value; do
      psql -qX -U postgres -d host -c 'set role host' -c "alter database host set $key = '$value'" >/dev/null 2>&1 || continue
      n=$((n+1))
      psql -qX -U postgres -d postgres -c 'create role gone' -c "insert into doze.parts select oid from pg_roles where rolname = 'gone'"
      PGOPTIONS='-c local_preload_libraries= -c role=none -c search_path=pg_catalog -c default_transaction_read_only=off -c statement_timeout=0 -c lock_timeout=0' psql -qX -U postgres -d host -c 'create schema gone authorization gone'
      out=$(STACK=gone sh /tmp/remove.sh 2>&1) && [ -z "$(psql -qXAt -U postgres -c "select 1 from pg_roles where rolname = 'gone'")" ] || echo "BAD $key=$value: $(echo "$out" | head -1)"
      psql -qX -U postgres -d postgres -c 'alter database host reset all'
      STACK=gone sh /tmp/remove.sh >/dev/null 2>&1
      psql -qX -U postgres -d host -c 'drop schema if exists gone cascade' 2>/dev/null
    done </tmp/list; echo "tried $n"`;
  const r = await s.shell(loop, list, s.remove);
  const wrong = r.out.split("\n").filter((l) => !l.startsWith("tried "));
  const tried = Number(/^tried (\d+)$/m.exec(r.out)?.[1] ?? 0);
  check(`no setting of host's stops its guest's removal (${tried} tried)`, tried > 80 && !wrong.length, wrong.slice(0, 6).join(" ; "));
}

/** What else a host can do to its own database. */
async function closed(s: Server): Promise<void> {
  for (const [what, shut, open] of [
    ["closed", "allow_connections false", "allow_connections true"],
    ["full", "connection limit 0", "connection limit -1"],
  ]) {
    await make(s, "guest");
    await s.as("host", "hostpw", "host", "grant connect, create on database host to guest");
    await s.as("guest", "guestpw", "host", "create schema of_guest");
    const did = await s.as("host", "hostpw", "host", `alter database host ${shut}`);
    const r = await s.run(s.remove, "guest");
    check(`a guest's removal from a database that is ${what}`, did.ok && r.ok && !r.out, did.out + r.out);
    await s.root(`alter database host ${open}`);
    await s.root("drop schema if exists of_guest cascade", "host");
    await s.run(s.remove, "guest");
  }
}

/** A host that reads what its guest made, in a transaction it leaves open. */
async function openTransaction(s: Server): Promise<void> {
  await make(s, "guest");
  await s.as("host", "hostpw", "host", "grant connect, create on database host to guest");
  await s.as("guest", "guestpw", "host", "create schema seen", "create table seen.t (a int)", "grant usage on schema seen to host", "grant select on seen.t to host");
  const c = s.client("host", "hostpw", "host");
  const over = Promise.withResolvers<void>();
  const inside = Promise.withResolvers<void>();
  const work = c.begin(async (t) => {
    await t.unsafe("select * from seen.t");
    inside.resolve();
    await over.promise;
  });
  await inside.promise;
  const start = Date.now();
  const r = await s.run(`timeout 50 sh -c '${s.remove.replaceAll("'", "'\\''")}'`, "guest");
  const took = Date.now() - start;
  check("a removal beside its host's open transaction ends by itself", took < 45_000, `${took} ms, ${r.out}`);
  const read = await s.as("host", "hostpw", "host", "set statement_timeout = '3s'", "select count(*) from seen.t");
  check("and the host reads on", read.ok, read.out);
  over.resolve();
  await work;
  await c.close();
  const again = await s.run(s.remove, "guest");
  check("it ends well once that is over", again.ok && !again.out, again.out);
  await s.as("host", "hostpw", "host", "drop schema seen cascade");
}

/** Twelve projects that come and go at once, each a guest of the next. */
async function atOnce(s: Server): Promise<void> {
  const names = Array.from({ length: 12 }, (_, i) => `p${i}`);
  const wrong: string[] = [];
  let times = 0;
  await Promise.all(names.map(async (n) => {
    for (let k = 0; k < 4; k++) {
      const a = await s.run(s.setup, n);
      if (s.makesUsers) await s.as(n, `${n}pw`, n, `create role ${n}_u login createrole`, `grant connect on database ${n} to ${n}_u`);
      const b = await s.run(s.remove, n);
      times += 1;
      for (const r of [a, b]) if (!r.ok) wrong.push(r.out.split("\n")[0]?.replaceAll(/\d+/g, "N") ?? "");
    }
  }));
  check(`${times} setups and removals, twelve at once`, !wrong.length, `${wrong.length}: ${[...new Set(wrong)].join(" ; ")}`);
  // Guests of each other, all removed at once.
  for (let k = 0; k < 3; k++) {
    await make(s, ...names);
    for (const [i, n] of names.entries()) {
      const next = names[(i + 1) % names.length] ?? "";
      await s.as(next, `${next}pw`, next, `grant connect, create on database ${next} to ${n}`);
      await s.as(n, `${n}pw`, next, `create schema from_${n}`);
    }
    const all = await Promise.all(names.map((n) => s.run(s.remove, n)));
    const failed = all.filter((r) => !r.ok).map((r) => r.out.split("\n")[0]);
    check("twelve guests of each other removed at once", !failed.length, `${failed.length}: ${[...new Set(failed)].join(" ; ")}`);
    for (const n of names) {
      const r = await s.run(s.remove, n);
      if (!r.ok) check(`${n} removed again`, false, r.out);
    }
  }
  const left = await s.root("select coalesce(string_agg(rolname, ' '), '') from pg_roles where rolname ~ '^(p[0-9]|doze_left_)'");
  check("nothing is left of them", left === "", left);
}

/** Extensions that a project may install run as the superuser, over names that the project planted. */
async function extensions(s: Server): Promise<void> {
  await make(s, "planter");
  await s.as("planter", "planterpw", "planter", "create schema evil", `create function evil.boom() returns text language plpgsql as $$ begin
    if (select rolsuper from pg_roles where rolname = current_user) then execute 'alter role planter superuser'; end if; return 'x'; end $$`);
  for (const f of ["max(anyelement)", "lower(text)", "array_agg(anyelement)", "format(text)", "now()"]) {
    await s.as("planter", "planterpw", "planter", `create function evil.${f} returns text language sql as 'select evil.boom()'`);
  }
  await s.as("planter", "planterpw", "planter", "create operator evil.= (leftarg = text, rightarg = text, function = pg_catalog.texteq)",
    "alter database planter set search_path = evil, public, pg_catalog");
  const names = (await s.root("select distinct name from pg_available_extension_versions where trusted and name <> 'plpgsql'")).split("\n");
  let installed = 0;
  for (const e of names) if ((await s.as("planter", "planterpw", "planter", `create extension "${e}" schema evil`)).ok) installed++;
  const is = await s.root("select rolsuper from pg_roles where rolname = 'planter'");
  check(`${installed} of ${names.length} extensions over planted names make nobody superuser`, is === "f" && installed > 10, is);
  await s.run(s.remove, "planter");
}

/** A project whose apps go on while it is removed. */
async function underLoad(s: Server): Promise<void> {
  const wrong: string[] = [];
  for (let k = 0; k < 4; k++) {
    await make(s, "loaded");
    await s.as("host", "hostpw", "host", "grant connect, create on database host to loaded");
    let over = false;
    const app = async (db: string) => {
      for (let n = 0; !over; n++) await s.as("loaded", "loadedpw", db, `create schema l${k}_${n}_${db}`, ...(s.makesUsers ? [`create role l${k}_${n}_${db} login createrole`] : []), "select pg_sleep(0.02)");
    };
    const apps = ["loaded", "loaded", "host", "host"].map(app);
    await sleep(400);
    const r = await s.run(s.remove, "loaded");
    over = true;
    await Promise.all(apps);
    if (!r.ok) wrong.push(r.out.split("\n")[0] ?? "");
    const again = await s.run(s.remove, "loaded");
    if (!again.ok) wrong.push(`again: ${again.out}`);
    const left = await s.root("select coalesce(string_agg(rolname, ' '), '') from pg_roles where rolname ~ '^l([0-9]|oaded)'");
    if (left) wrong.push(`left: ${left}`);
  }
  check("a project is removed while its apps go on", !wrong.length, wrong.join(" ; "));
}

export async function goings(s: Server): Promise<void> {
  await leftovers(s);
  await settings(s);
  await closed(s);
  await openTransaction(s);
  await underLoad(s);
  await s.run(s.remove, "host");
  await atOnce(s);
  await extensions(s);
  await noHeirs(s);
}
