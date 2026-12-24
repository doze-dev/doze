// Whether one project can reach another's data in the Postgres that projects share: the recipe's own texts
// (crates/doze-config/recipes/postgres.hcl) on real servers, and every client coming in through the published port.
//
//   bun tools/shared-postgres/attack.ts <engine set> [--no-users] [version …]
//
// With `--no-users` a project's role may not create users (no CREATEROLE), whatever the recipe says.
// `<engine set>` is a folder with doze-containerd and what it needs, such as doze-containers makes under
// target/containers-assets. The engine it starts is a throwaway one, in a temporary folder, and is gone afterwards; it
// pulls the images. Needs the `docker` command. Run it after every change to the recipe, and for every new Postgres.
import { SQL, spawn } from "bun";
import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

const [set, ...rest] = process.argv.slice(2);
if (!set) throw new Error("usage: bun attack.ts <engine set> [--no-users] [version …]");
const asked = rest.filter((a) => a !== "--no-users");
const versions = asked.length ? asked : ["16", "18"];
// Short: a socket's path has to fit in 104 bytes.
const dir = mkdtempSync(join(tmpdir(), "dzpg-"));
const run = join(dir, "r");
const assets = join(dir, "e", basename(set));
mkdirSync(run);
cpSync(set, assets, { recursive: true });
const env = {
  PATH: process.env.PATH ?? "",
  HOME: dir,
  TMPDIR: tmpdir(),
  DOCKER_HOST: `unix://${run}/docker.sock`,
};

const text = await Bun.file(join(import.meta.dir, "../../crates/doze-config/recipes/postgres.hcl")).text();
const recipe = rest.includes("--no-users") ? text.replaceAll(" LOGIN CREATEROLE", " LOGIN NOCREATEROLE") : text;
/** What the container runs instead of the image's own command. */
const starts: string[] = JSON.parse(/^ {2}command = (\[.*\])$/m.exec(recipe)?.[1] ?? "[]");
/** The text of `setup` or `remove`, as the container's shell gets it. */
function command(name: string): string {
  const start = `    ${name} = <<-SH\n`;
  const from = recipe.indexOf(start) + start.length;
  const text = recipe.slice(from, recipe.indexOf("\n    SH\n", from));
  return `${text.replaceAll(/^ {6}/gm, "").replaceAll("$${", "${")}\n`;
}
const setup = command("setup");
const remove = command("remove");
/** Whether projects may make users: more to try. */
const makesUsers = / LOGIN CREATEROLE/.test(recipe);

type Said = { ok: boolean; out: string };
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
function check(what: string, held: boolean, said = ""): void {
  if (!held) bad++;
  const more = said ? `  | ${said.replaceAll(/\s+/g, " ").slice(0, 160)}` : "";
  console.log(`  ${held ? "ok " : "BAD"} ${what}${more}`);
}

async function docker(...args: string[]): Promise<Said> {
  const p = spawn(["docker", ...args], { env, stdout: "pipe", stderr: "pipe" });
  const [out, err] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
  return { ok: (await p.exited) === 0, out: (out + err).trim() };
}

/** One server, with the ways in: a project's command, a client from outside, and the superuser from inside. */
class Server {
  private port = 0;
  constructor(private readonly name: string) {}

  async start(image: string): Promise<void> {
    const made = await docker("run", "-d", "--name", this.name, "-p", "127.0.0.1::5432", image, ...starts);
    if (!made.ok) throw new Error(made.out);
    await this.ready();
  }

  async ready(): Promise<void> {
    for (let i = 0; i < 240; i++) {
      if ((await docker("exec", this.name, "pg_isready", "-h", "127.0.0.1", "-U", "postgres")).ok) {
        this.port = Number((await docker("port", this.name, "5432")).out.split("\n")[0]?.split(":").pop());
        return;
      }
      await sleep(250);
    }
    throw new Error(`${this.name} is not ready`);
  }

  async restart(): Promise<void> {
    await docker("restart", this.name);
    await this.ready();
  }

  run(text: string, project: string): Promise<Said> {
    return docker("exec", "-e", `STACK=${project}`, "-e", `PASSWORD=${project}pw`, this.name, "/bin/sh", "-c", text);
  }

  client(user: string, password: string, database: string): SQL {
    return new SQL({
      hostname: "127.0.0.1",
      port: this.port,
      username: user,
      password,
      database,
      max: 1,
      connectionTimeout: 8,
      tls: false,
    });
  }

  /** `sql` as `user`, one after another on one connection, up to the first refusal. */
  async as(user: string, password: string, database: string, ...sql: string[]): Promise<Said> {
    const c = this.client(user, password, database);
    const out: string[] = [];
    try {
      for (const q of sql) {
        const rows = await c.unsafe(q);
        out.push([...rows].map((r) => Object.values(r).join(",")).join(";"));
      }
      return { ok: true, out: out.filter(Boolean).join("/") };
    } catch (e) {
      return { ok: false, out: e instanceof Error ? e.message : String(e) };
    } finally {
      await c.close({ timeout: 0 }).catch(() => {});
    }
  }

  async root(sql: string, database = "postgres"): Promise<string> {
    return (await docker("exec", this.name, "psql", "-XqAt", "-U", "postgres", "-d", database, "-c", sql)).out;
  }
}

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
  const all = await Promise.all([...names, ...names].map((n) => s.run(setup, n)));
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
  if (makesUsers) await s.as("shop", "shoppw", "shop", sql);
  else await s.root(sql);
  const made = await s.run(setup, "late");
  check("setup refuses a name that is taken", !made.ok && made.out.includes("called late here"), made.out);
  const gone = await s.run(remove, "late");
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
  if (!makesUsers) return;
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
  const again = await s.run(setup, "shop");
  check("its setup runs again", again.ok && !again.out, again.out);
  const supers = await s.root("select string_agg(rolname, ' ') from pg_roles where rolsuper");
  check("there is one superuser", supers === "postgres", supers);
}

async function removal(s: Server): Promise<void> {
  let over = false;
  const busy = (async () => {
    while (!over) await s.as("shop", "shoppw", "shop", "select 1");
  })();
  const gone = await s.run(remove, "shop");
  over = true;
  await busy;
  check("shop is removed while it keeps connecting", gone.ok && !gone.out, gone.out);
  const roles = await s.root("select string_agg(rolname, ' ' order by rolname) from pg_roles where rolname !~ '^(pg_|doze_left_)'");
  const want = makesUsers ? "a-b blog market market_team orphan postgres we ird" : "a-b blog late market postgres we ird";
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
    ["removed again", remove, "shop"],
    ["set up again", setup, "shop"],
    ["a name with a space removed", remove, "we ird"],
  ] as const) {
    const r = await s.run(text, project);
    check(what, r.ok && !r.out, r.out);
  }
  const left = await s.root("select count(*) from pg_roles where rolname ~ '^(doze_left_|we ird)'");
  check("nothing is left of anybody", left === "0", left);
  const old = await s.as("shop", "shoppw", "shop", "select count(*) from pg_class where relname = 'pg_roles'");
  check("shop's new database is empty", old.out === "1", old.out);
  for (const name of ["postgres", "pg_x", "template1", "doze"]) {
    const r = await s.run(setup, name);
    check(`a project called ${name}`, !r.ok, r.out);
  }
  await s.restart();
  const none = await s.root("select rolpassword is null from pg_authid where rolname = 'postgres'");
  check("the superuser has no password after a restart", none === "t", none);
}

const log = Bun.file(join(dir, "engine.log"));
const program = ["doze-containerd", "doze-containersd"].map((n) => join(assets, n)).find((p) => existsSync(p));
if (!program) throw new Error(`no engine in ${set}`);
const flags = ["--data", join(dir, "d"), "--run", run, "--assets", assets, "--no-names", "--idle-exit-secs", "never"];
const engine = spawn([program, ...flags], { env, stdout: log, stderr: log });
try {
  for (let i = 0; i < 150 && !existsSync(join(run, "docker.sock")); i++) await sleep(100);
  for (const version of versions) {
    console.log(`postgres:${version}`);
    const s = new Server(`pg${version}`);
    await s.start(`postgres:${version}`);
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
  }
} catch (e) {
  bad++;
  console.log(e);
} finally {
  engine.kill();
  await engine.exited;
  // The engine's machine, by the exact pid of the one with this folder in its command.
  const ps = spawn(["ps", "-Aww", "-o", "pid=,command="], { stdout: "pipe" });
  for (const line of (await new Response(ps.stdout).text()).split("\n")) {
    const pid = /^\s*(\d+) /.exec(line)?.[1];
    if (pid && line.includes(`${assets}/doze-vmm --run ${run} `)) process.kill(Number(pid));
  }
  await sleep(500);
  rmSync(dir, { recursive: true, force: true });
}
console.log(bad ? `${bad} did not hold` : "every one held");
process.exit(bad ? 1 : 0);
