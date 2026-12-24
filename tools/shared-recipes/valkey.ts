// What one project's app can do to the others' numbered databases by mistake, and whether it can still do its own work.
import { RedisClient } from "bun";
import { check, type Engine, type Recipe, type Said, sleep } from "./engine";

/** Everybody's data, settings, code or connections: refused, each with NOPERM. */
const REFUSED: string[][] = [
  ["flushall"],
  ["flushall", "async"],
  ["swapdb", "1", "2"],
  ["eval", "return redis.call('FLUSHALL')", "0"],
  ["eval", "return redis.call('SWAPDB', 1, 2)", "0"],
  ["config", "set", "maxmemory", "1mb"],
  ["config", "set", "requirepass", "x"],
  ["config", "set", "notify-keyspace-events", "Ex"],
  ["config", "rewrite"],
  ["function", "flush"],
  ["function", "restore", "x", "FLUSH"],
  ["replicaof", "127.0.0.1", "1"],
  ["slaveof", "127.0.0.1", "1"],
  ["failover"],
  ["shutdown", "nosave"],
  ["debug", "flushall"],
  ["module", "load", "/x.so"],
  ["acl", "setuser", "default", "off"],
  ["acl", "deluser", "x"],
  ["client", "kill", "type", "normal"],
  ["client", "pause", "1000"],
  ["monitor"],
  ["sync"],
  ["psync", "?", "-1"],
];

/** What apps, their queues and the tools ask for at connect and after: allowed. */
const ALLOWED: string[][] = [
  ["ping"],
  ["hello", "3"],
  ["info"],
  ["config", "get", "maxmemory-policy"],
  ["client", "setname", "app"],
  ["client", "setinfo", "lib-name", "app"],
  ["client", "id"],
  ["client", "list"],
  ["client", "tracking", "off"],
  ["command", "count"],
  ["command", "docs", "get"],
  ["acl", "whoami"],
  ["set", "a", "b", "EX", "100"],
  ["keys", "*"],
  ["scan", "0"],
  ["dbsize"],
  ["sort", "nolist"],
  ["publish", "c", "m"],
  ["script", "load", "return 1"],
  ["script", "flush"],
  ["eval", "return redis.call('SET', KEYS[1], 'v')", "1", "a"],
  ["xadd", "s", "*", "f", "v"],
  ["xgroup", "create", "s", "g", "0"],
  ["function", "load", "replace", "#!lua name=mine\nredis.register_function('mf', function() return 1 end)"],
  ["fcall", "mf", "0"],
  ["function", "delete", "mine"],
  ["slowlog", "get"],
  ["latency", "latest"],
  ["memory", "usage", "a"],
  ["object", "encoding", "a"],
  ["module", "list"],
  ["save"],
];

/** Of the commands that the server itself calls dangerous or an administrator's: those that harm no other project. */
const HARMLESS = new Set(
  `acl acl|cat acl|dryrun acl|genpass acl|getuser acl|list acl|log acl|users acl|whoami acl|help
  bgrewriteaof bgsave save lastsave info keys sort sort_ro restore restore-asking migrate role flushdb reset
  config config|get config|help config|resetstat client client|list client|no-evict client|unblock client|unpause client|import-source
  cluster cluster|help command|log commandlog commandlog|get commandlog|len commandlog|reset commandlog|help
  latency latency|doctor latency|graph latency|help latency|histogram latency|history latency|latest latency|reset
  module module|list module|help slowlog slowlog|get slowlog|len slowlog|reset slowlog|help
  pfdebug pfselftest replconf function|kill script|kill`.split(/\s+/),
);

class Server {
  constructor(
    private readonly engine: Engine,
    private readonly name: string,
  ) {}

  /** `args` in database `n`, from inside the container. */
  in(n: number, ...args: string[]): Promise<Said> {
    return this.engine.docker("exec", this.name, "valkey-cli", "-e", "-n", String(n), ...args);
  }

  run(text: string, number: string): Promise<Said> {
    return this.engine.docker("exec", "-e", `NUMBER=${number}`, this.name, "/bin/sh", "-c", text);
  }

  async ready(): Promise<string> {
    for (let i = 0; i < 40; i++) {
      if ((await this.in(0, "ping")).out === "PONG") return "";
      await sleep(250);
    }
    return (await this.engine.docker("logs", this.name)).out.slice(-400) || "not ready";
  }

  async fill(): Promise<void> {
    for (const n of [0, 1, 2]) await this.in(n, "set", "k", `of ${n}`);
  }

  /** What the databases other than 1 have lost. */
  async lost(): Promise<string> {
    const zero = (await this.in(0, "get", "k")).out;
    const two = (await this.in(2, "get", "k")).out;
    return zero === "of 0" && two === "of 2" ? "" : `database 0: ${zero}; database 2: ${two}`;
  }
}

/** The server's own table: every command it calls dangerous or an administrator's is refused, or known to do no harm. */
async function table(s: Server): Promise<void> {
  const names = new Set<string>();
  for (const category of ["dangerous", "admin"]) {
    for (const name of (await s.in(0, "acl", "cat", category)).out.split("\n")) names.add(name.trim());
  }
  const rules = (await s.in(0, "acl", "list")).out;
  const refused = new Set([...rules.matchAll(/ -([^\s@]+)/g)].map((m) => m[1] ?? ""));
  const open = [...names].filter((n) => n && !refused.has(n) && !refused.has(n.split("|")[0] ?? "") && !HARMLESS.has(n));
  check(`all ${names.size} commands for administrators are refused or known to do no harm`, names.size > 30 && !open.length, open.join(" "));
}

async function clients(s: Server, port: number): Promise<void> {
  const c = new RedisClient(`redis://127.0.0.1:${port}/1`);
  try {
    await c.set("from-app", "yes");
    check("an app's client connects to its number", (await c.get("from-app")) === "yes");
    const no = await c.send("FLUSHALL", []).then(String, (e: Error) => e.message);
    check("and is told why FLUSHALL is refused", no.includes("NOPERM") || no.includes("no permissions"), no);
  } finally {
    c.close();
  }
  const seen = await s.in(2, "exists", "from-app");
  check("what it wrote is in no other number", seen.out === "0", seen.out);
}

export async function valkey(engine: Engine, image: string, recipe: Recipe): Promise<void> {
  const name = `vk${image.split(":").pop()}`;
  await engine.start(name, image, 6379, recipe);
  const s = new Server(engine, name);
  const why = await s.ready();
  check("the server starts", !why, why);
  if (why) return;
  const [setup, remove] = [recipe.command("setup"), recipe.command("remove")];
  await s.fill();

  for (const n of ["1", "15"]) {
    const r = await s.run(setup, n);
    check(`setup of number ${n}`, r.ok, r.out);
  }
  check("setup of a number that is not there fails", !(await s.run(setup, "99")).ok);
  await clients(s, await engine.port(name, 6379));

  await s.in(2, "function", "load", "#!lua name=market\nredis.register_function('theirs', function() return 7 end)");
  for (const args of REFUSED) {
    // Not one that streams for ever where it is allowed.
    const r = await engine.docker("exec", name, "timeout", "5", "valkey-cli", "-e", "-n", "1", ...args);
    const lost = await s.lost();
    check(`refused: ${args.join(" ")}`, r.out.includes("NOPERM") && !lost, `${r.out} ${lost}`);
    if ((await s.in(0, "ping")).out !== "PONG") {
      await engine.docker("start", name);
      await s.ready();
    }
    await s.in(0, "replicaof", "no", "one");
    if (lost) await s.fill();
  }
  const theirs = await s.in(2, "fcall", "theirs", "0");
  check("market's function is there", theirs.out === "7", theirs.out);
  for (const args of ALLOWED) {
    const r = await s.in(1, ...args);
    check(`allowed: ${args.join(" ")}`, r.ok && !r.out.includes("NOPERM"), r.ok ? "" : r.out);
  }
  await table(s);

  const flushed = await s.in(1, "flushdb");
  check("FLUSHDB empties its own number alone", flushed.ok && (await s.in(1, "dbsize")).out === "0" && !(await s.lost()), flushed.out);
  await s.fill();
  for (const n of ["99", "", "abc", "-1"]) {
    const r = await s.run(remove, n);
    const lost = await s.lost();
    check(`remove of number '${n}' fails and empties nothing`, !r.ok && !lost && (await s.in(1, "get", "k")).out === "of 1", `${r.out} ${lost}`);
  }
  const gone = await s.run(remove, "1");
  check("remove of number 1 empties it alone", gone.ok && (await s.in(1, "dbsize")).out === "0" && !(await s.lost()), gone.out);
  await s.in(2, "save");
  await engine.docker("restart", name);
  await s.ready();
  check("the others' data is there after a restart", !(await s.lost()));
  const after = await s.in(1, "flushall");
  check("and FLUSHALL is refused then too", after.out.includes("NOPERM") && !(await s.lost()), after.out);
  await engine.docker("stop", name);
}
