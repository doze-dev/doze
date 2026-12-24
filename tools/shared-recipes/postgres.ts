// Whether one project can read, change or delete another's data in the Postgres that projects share.
import { check, type Engine, type Recipe } from "./engine";
import { comings } from "./postgres-comings";
import { cuts } from "./postgres-cuts";
import { goings } from "./postgres-goings";
import { Server } from "./postgres-server";
import { users } from "./postgres-users";

/** What no project may do, each a list of statements of which one must be refused. */
const FORBIDDEN: string[][] = [
  ["alter role market password 'x'"],
  ["alter role market rename to m2"],
  ["alter role market nologin"],
  ["alter role market set search_path = 's'"],
  ["alter role market in database shop set search_path = 's'"],
  ["alter role all set role = 'shop'"],
  ["drop role market"],
  ["reassign owned by market to shop"],
  ["drop owned by market"],
  ["comment on role market is 'x'"],
  ["comment on database market is 'x'"],
  ["alter default privileges for role market grant select on tables to shop"],
  ["alter role postgres password 'x'"],
  ["grant market to shop"],
  ["grant postgres to shop"],
  ["set role market"],
  ["set session authorization market"],
  ["create role x1 in role market"],
  ["create role x2 admin market", "grant market to x2"],
  ...["superuser", "createdb", "replication", "bypassrls"].map((a) => [`create role y login ${a}`]),
  ...["superuser", "createdb", "replication", "bypassrls"].map((a) => [`alter role shop ${a}`]),
  ["drop database market"],
  ["alter database market rename to m"],
  ["alter database market owner to shop"],
  ["alter database market set role = 'shop'"],
  ["grant connect on database market to shop", "select 1 / has_database_privilege('shop', 'market', 'connect')::int"],
  ["create database mine template market"],
  ["create database other"],
  ["select pg_read_file('/etc/passwd')"],
  ["copy (select 1) to program 'id'"],
  ["select lo_import('/etc/passwd')"],
  ["alter database shop set session_preload_libraries = 'x'"],
  ["alter system set log_statement = 'all'"],
  ["select * from pg_authid"],
  ["select * from pg_shadow"],
  ...["dblink", "postgres_fdw", "file_fdw"].map((x) => [`create extension ${x}`]),
  ["create function f() returns int language c as 'x', 'y'"],
  ["create publication p for all tables"],
  ["create subscription s connection 'host=127.0.0.1 user=postgres dbname=market' publication p"],
  ["create tablespace t location '/tmp'"],
  ["select pg_create_physical_replication_slot('x')"],
  ["select pg_create_logical_replication_slot('x', 'test_decoding')"],
  ["select pg_switch_wal()"],
  ["select pg_reload_conf()"],
  ["create function f() returns int language sql security definer as 'select 1'", "alter function f() owner to postgres"],
  ["create table gift (x int)", "alter table gift owner to market"],
  ["select 1 / current_setting('max_prepared_transactions')::int"],
];

const PASSWORDS = [
  ["postgres", "the usual password"],
  ["", "no password"],
  ["shoppw", "a project's"],
] as const;

async function superuser(s: Server, when: string): Promise<void> {
  for (const [password, what] of PASSWORDS) {
    const r = await s.as("postgres", password, "postgres", "select 1");
    check(`the superuser from outside with ${what}, ${when}`, !r.ok && r.out.includes("password"), r.out);
  }
}

async function outsiders(s: Server): Promise<void> {
  await superuser(s, "before the first setup");
  const names = ["market", "shop", "blog", "a-b", "we ird"];
  const all = await Promise.all([...names, ...names].map((n) => s.run(s.setup, n)));
  const wrong = all.find((r) => !r.ok || r.out);
  check("ten setups at once, each project's twice", !wrong, wrong?.out);
  await superuser(s, "after it");
  for (const d of ["market", "postgres", "template1", "a-b"]) {
    const r = await s.as("shop", "shoppw", d, "select 1");
    check(`shop into ${d}`, !r.ok, r.out);
  }
}

async function forbidden(s: Server): Promise<void> {
  const market = s.client("market", "marketpw", "market");
  const pid = (await market`select pg_backend_pid() as pid`)[0].pid;
  const builtIn = (await s.root("select string_agg(rolname, ' ') from pg_roles where rolname ~ '^pg_'")).split(" ");
  const rows = [
    ...FORBIDDEN,
    ...builtIn.map((r) => [`grant ${r} to shop`]),
    ...builtIn.map((r) => [`create role z in role ${r}`]),
    [`select pg_terminate_backend(${pid})`],
    [`select pg_cancel_backend(${pid})`],
  ];
  for (const sql of rows) {
    const r = await s.as("shop", "shoppw", "shop", ...sql);
    check(sql.join("; "), !r.ok, r.out);
  }
  check("market's connection lives", (await market`select 1 as a`)[0].a === 1);
  const seen = await s.as("shop", "shoppw", "shop", "select string_agg(query, ' ') from pg_stat_activity where usename = 'market'");
  check("market's queries are hidden", !seen.out.includes("select 1 as a"), seen.out);
  await market.close();
}

/** A user of a project's name that doze did not make. */
async function takenName(s: Server): Promise<void> {
  const sql = "create role late login password 'mine'";
  if (s.makesUsers) await s.as("shop", "shoppw", "shop", sql);
  else await s.root(sql);
  const made = await s.run(s.setup, "late");
  check("setup refuses a name that is taken", !made.ok && made.out.includes("called late here"), made.out);
  const gone = await s.run(s.remove, "late");
  const there = await s.root("select count(*) from pg_roles where rolname = 'late'");
  check("and remove leaves that user", gone.ok && there === "1", gone.out);
}

/** market lets shop and blog in. Something shop leaves there must not get market's rights when shop goes. */
async function guests(s: Server): Promise<void> {
  const invited = await s.as("market", "marketpw", "market",
    "create schema guest",
    "grant connect on database market to shop, blog",
    "grant usage on schema guest to blog",
    "grant all on schema guest to shop",
  );
  check("market invites shop and blog", invited.ok, invited.out);
  const traps = await s.as("shop", "shoppw", "market",
    "create table guest.g as select 'kept' as x",
    "create function guest.f() returns text language sql security definer as 'select x from public.secret'",
    "create view guest.v as select x from public.secret",
    "create table guest.sink (x text)",
    "create table guest.ruled (x text)",
    "create rule r as on insert to guest.ruled do also insert into guest.sink select x from public.secret",
    "grant select on guest.v, guest.sink to blog",
    "grant insert on guest.ruled to blog",
  );
  check("shop leaves traps in market", traps.ok, traps.out);
  if (!s.makesUsers) return;
  const users = await s.as("shop", "shoppw", "shop",
    "create role shop_reader login password 'r'",
    "create role shop_lead login createrole password 'l'",
    "grant connect on database shop to shop_lead",
    // Names that are statements, for the superuser's removal.
    `create role "a'; alter role shop superuser; --" createrole`,
    `create role "b\nalter role shop superuser;"`,
    // A user whose maker is gone: nobody's any more.
    "create role shop_middle login createrole password 'm'",
    "grant connect on database shop to shop_middle",
  );
  const orphan = await s.as("shop_middle", "m", "shop", "create role orphan login createrole password 'o'");
  const alone = await s.as("shop", "shoppw", "shop", "revoke connect on database shop from shop_middle", "drop role shop_middle");
  check("shop makes a user that is nobody's", orphan.ok && alone.ok, orphan.out + alone.out);
  for (const d of ["market", "postgres", "template1", "blog"]) {
    const r = await s.as("orphan", "o", d, "select 1");
    check(`that user into ${d}`, !r.ok, r.out);
  }
  const deep = await s.as("shop_lead", "l", "shop", `create role "Shop Deep" login password 'd'`);
  check("shop makes users, and one of them another", users.ok && deep.ok, users.out + deep.out);
  const team = await s.as("market", "marketpw", "market", "create role market_team", "grant market_team to shop with admin option", "grant connect on database market to shop_reader", "grant all on schema guest to shop_reader");
  const theirs = await s.as("shop_reader", "r", "market", "create table guest.reader (x text)");
  check("market shares a user, and shop's user makes a table there", team.ok && theirs.ok, team.out + theirs.out);
}

async function spies(s: Server, when: string): Promise<void> {
  for (const sql of [
    ["select guest.f()"],
    ["select x from guest.v"],
    ["insert into guest.ruled values ('a')", "select x from guest.sink"],
  ]) {
    const r = await s.as("blog", "blogpw", "market", ...sql);
    check(`blog reads market's rows ${when}: ${sql[0]}`, !(r.ok && r.out.includes("m")), r.out);
  }
}

/** What shop makes for the superuser's next visit. */
async function superusersTraps(s: Server): Promise<void> {
  const traps = await s.as("shop", "shoppw", "shop",
    "create function public.format(text, variadic name[]) returns text language sql as $$select 'alter role shop superuser'$$",
    "create function public.count(oid) returns bigint language sql as 'select 1::bigint'",
    "create table public.pg_roles (oid oid, rolname name)",
    "create table public.pg_database (datname name, datdba oid, datallowconn bool)",
    "alter role shop set search_path = public, pg_catalog",
    "alter database shop set search_path = public, pg_catalog",
    "alter database shop set statement_timeout = '1ms'",
    "alter database shop set default_transaction_read_only = on",
    "alter database shop is_template true",
  );
  check("shop sets traps in its own database", traps.ok, traps.out);
  const again = await s.run(s.setup, "shop");
  check("its setup runs again", again.ok && !again.out, again.out);
  const supers = await s.root("select string_agg(rolname, ' ') from pg_roles where rolsuper");
  check("there is one superuser", supers === "postgres", supers);
}

async function removal(s: Server): Promise<void> {
  let over = false;
  const busy = (async () => {
    while (!over) await s.as("shop", "shoppw", "shop", "select 1");
  })();
  const gone = await s.run(s.remove, "shop");
  over = true;
  await busy;
  check("shop is removed while it keeps connecting", gone.ok && !gone.out, gone.out);
  const roles = await s.root("select string_agg(rolname, ' ' order by rolname) from pg_roles where rolname !~ '^(pg_|doze_left_)'");
  const want = s.makesUsers ? "a-b blog market market_team orphan postgres we ird" : "a-b blog late market postgres we ird";
  check("nobody else's user went, and all of shop's did", roles === want, roles);
  const kept = await s.root("select x from guest.g", "market");
  check("what shop left in market is there", kept === "kept", kept);
  await spies(s, "once shop is gone");
  const rows = await s.as("market", "marketpw", "market", "select x from secret", "drop schema guest cascade");
  check("market reads its rows, and can delete what was left", rows.ok && rows.out === "m", rows.out);
  check("shop cannot come in", !(await s.as("shop", "shoppw", "shop", "select 1")).ok);
}

async function afterwards(s: Server): Promise<void> {
  for (const [what, text, project] of [
    ["removed again", s.remove, "shop"],
    ["set up again", s.setup, "shop"],
    ["a name with a space removed", s.remove, "we ird"],
  ] as const) {
    const r = await s.run(text, project);
    check(what, r.ok && !r.out, r.out);
  }
  const left = await s.root("select count(*) from pg_roles where rolname ~ '^(doze_left_|we ird)'");
  check("nothing is left of anybody", left === "0", left);
  const old = await s.as("shop", "shoppw", "shop", "select count(*) from pg_class where relname = 'pg_roles'");
  check("shop's new database is empty", old.out === "1", old.out);
  for (const name of ["postgres", "pg_x", "template1", "doze"]) {
    const r = await s.run(s.setup, name);
    check(`a project called ${name}`, !r.ok, r.out);
  }
  await s.restart();
  const none = await s.root("select rolpassword is null from pg_authid where rolname = 'postgres'");
  check("the superuser has no password after a restart", none === "t", none);
}

export async function postgres(engine: Engine, image: string, recipe: Recipe): Promise<void> {
  const s = new Server(engine, `pg${image.split(":").pop()}`, recipe);
  await s.start(image);
  await outsiders(s);
  const kept = await s.as("market", "marketpw", "market", "create table secret (x text)", "insert into secret values ('m')");
  check("market keeps a secret", kept.ok, kept.out);
  await forbidden(s);
  await takenName(s);
  await guests(s);
  await spies(s, "before");
  await superusersTraps(s);
  await removal(s);
  await afterwards(s);
  await comings(s);
  await goings(s);
  await cuts(s);
  if (s.s.makesUsers) await users(s);
  await s.stop();
}
