// The shared-containers fixture: stacks that use the same containers, and doze's own daemon that runs them: two of
// postgres:18 told apart by name (`postgres-18`, `analytics`), valkey-9, a RabbitMQ (no database), and one no stack
// uses; and a shop that has a shared container in every state one can be in. market is the Go fixture's market with its
// postgres and redis shared, so its tiles and its map are read beside the ones without.
//
//   bun run crates/doze-control/testdata/shared/make.ts
//
// writes market.ndjson, shop.ndjson, shared.ndjson, shop-states.ndjson and shared-states.ndjson beside itself.

type Any = any; // the wire's own shapes, checked by the script reader (`Script::parse` refuses what it does not know)

const here = import.meta.dir;
const epoch = Date.UTC(2026, 9, 11, 14, 4, 40);
const ago = (sec: number) => new Date(epoch - sec * 1000).toISOString().replace(".000Z", "Z");
const never = "0001-01-01T00:00:00Z";
const ms = (n: number) => n * 1_000_000;
const mb = (n: number) => n * 1024 * 1024;

const PG = "postgres:18";
const VALKEY = "valkey/valkey:9";
const RABBIT = "rabbitmq:4";

/** What the daemon of `stack` says of a container it shares: which one, where by its own name and by the common one, and nothing of its state. */
const shares = (stack: string, name: string, image: string, shared: string, port: number, url = "", env = ""): Any => ({
  name, kind: "container", engine: "docker", run: image, state: "shared", shared,
  address: `${name}.${stack}.doze:${port}`, endpoint: `${name}.${stack}.doze:${port}`, domain: `${name}.${stack}.doze`,
  shared_address: `${shared}.shared.doze:${port}`, url, url_shown: url.replace(/:[^:@/]+@/, ":••••@"), env_var: env, declared: true,
});

const lines = (entries: Any[]) => entries.map((e) => JSON.stringify(e)).join("\n") + "\n";
const event = (sec: number, kind: string, instance: string, rest: Any = {}) => ({
  frame: { topic: "journal", at: never, event: { seq: 0, time: ago(sec), kind, instance, ...rest } },
});
const stats = (rows: [string, number, number, number][]) => ({
  frame: { topic: "stats", at: never, stats: rows.map(([name, ram, cpu, conns]) => ({ name, pid: 1, ram: mb(ram), cpu, conns })) },
});

// market: the Go script, its two databases shared.
const go = (await Bun.file(`${here}/../go/scripts/market.ndjson`).text()).trim().split("\n").map((l) => JSON.parse(l) as Any);
const shared = new Set(["postgres", "redis"]);
const market: Any[] = [];
let meters = 0;
const all = go.filter((e) => e.frame?.topic === "stats").length;
for (const e of go) {
  if (e.status) {
    e.status.dir = "~/Code/market";
    e.status.instances = e.status.instances.map((v: Any) =>
      v.name === "postgres" ? shares("market", "postgres", PG, "postgres-18", 5432, "postgres://market:sample@postgres.market.doze:5432/market", "DATABASE_URL")
      : v.name === "redis" ? shares("market", "redis", VALKEY, "valkey-9", 6379)
      : { ...v, holders: v.holders?.filter((h: Any) => !shared.has(h.name)) });
  }
  if (e.log && shared.has(e.log.instance)) continue;
  const f = e.frame;
  if (f?.topic === "logs" && shared.has(f.log?.instance)) continue;
  if (f?.topic === "journal" && shared.has(f.event?.instance)) continue;
  if (f?.topic === "console") continue;
  if (f?.topic === "stats") {
    // A minute of meters is enough to draw.
    if (++meters <= all - 60) continue;
    f.stats = f.stats.filter((s: Any) => !shared.has(s.name));
  }
  market.push(e);
}
await Bun.write(`${here}/market.ndjson`, lines(market));

// shop: a smaller one, half asleep.
const app = (name: string, state: string, ram: number, port: number, needs: string[]): Any => ({
  name, kind: "app", engine: "process", run: `go run ./cmd/${name}`, needs, state, pid: ram ? 4200 + port % 100 : 0,
  started_at: ram ? ago(7200) : never, idle_since: never, ram: mb(ram), cpu: ram ? 0.4 : 0,
  endpoint: `127.0.0.1:${port}`, address: `${name}.shop.doze:${port}`, domain: `${name}.shop.doze`,
});
const own = (name: string, image: string, state: string, ram: number, port: number, conns: number): Any => ({
  name, kind: "container", engine: "docker", run: image, state, started_at: ram ? ago(900) : never, idle_since: never, ram: mb(ram),
  conns, holders: conns ? [{ kind: "connection", count: conns }] : [], address: `${name}.shop.doze:${port}`,
  endpoint: `127.0.0.1:${port}`, domain: `${name}.shop.doze`, container: "running",
});
const shopIs = (instances: Any[]): Any => ({ status: { ok: true, idle_timeout: 300_000_000_000, stack: "shop", dir: "~/Code/shop", loaded: ago(7200), instances } });
const shop = [
  app("api", "active", 84, 8080, ["db", "cache", "events"]),
  app("web", "active", 140, 3000, ["api"]),
  app("worker", "reaped", 0, 8081, ["events", "queue", "db"]),
  app("reports", "active", 61, 8082, ["reports-db"]),
  shares("shop", "db", PG, "postgres-18", 5432, "postgres://shop:sample@db.shop.doze:5432/shop", "DATABASE_URL"),
  shares("shop", "reports-db", PG, "analytics", 5433, "postgres://reports:sample@reports-db.shop.doze:5433/reports", "DATABASE_URL"),
  shares("shop", "cache", VALKEY, "valkey-9", 6379),
  shares("shop", "queue", RABBIT, "rabbitmq-4", 5672),
  own("search", "getmeili/meilisearch:v1.11", "active", 92, 7700, 1),
  own("mail", "axllent/mailpit:v1.21", "reaped", 0, 1025, 0),
  { name: "events", kind: "module", engine: "kafka", state: "reaped", started_at: never, idle_since: never, address: "events.shop.doze:9092", domain: "events.shop.doze" },
  { name: "cloud", kind: "module", engine: "aws", state: "reaped", started_at: never, idle_since: never, address: "cloud.shop.doze:4566", domain: "cloud.shop.doze" },
];
const shopPlays = [
  { hold: true },
  event(7200, "wake", "web", { cause: { kind: "command" } }), event(7199, "ready", "web", { took: ms(1400) }),
  event(181, "wake", "api", { cause: { kind: "connection" } }), event(180, "ready", "api", { took: ms(900) }),
  stats([["api", 84, 0.4, 1], ["web", 140, 0.4, 0], ["search", 92, 0.2, 1]]),
];
await Bun.write(`${here}/shop.ndjson`, lines([shopIs(shop), ...shopPlays]));

// doze's own daemon for them.
const uses = (...stacks: string[]) => stacks.map((stack) => ({ name: stack, dir: `~/Code/${stack}`, made: true }));
const holds = (name: string, image: string, port: number, state: string, more: Any = {}): Any => ({
  name, kind: "container", engine: "docker", run: image, state, started_at: never, idle_since: never,
  address: `${name}.shared.doze:${port}`, endpoint: `${name}.shared.doze:${port}`, domain: `${name}.shared.doze`, ...more,
});
const awake = (conns: number, ram: number) => ({ started_at: ago(180), conns, ram: mb(ram), cpu: 0.3, holders: [{ kind: "connection", count: conns }], container: "running" });
const ownerIs = (instances: Any[]): Any => ({ status: { ok: true, idle_timeout: 120_000_000_000, stack: "shared", dir: "~/.doze/shared", instances } });
const owner = [
  holds("postgres-18", PG, 5432, "active", { ...awake(12, 64), used_by: uses("market", "shop") }),
  holds("analytics", PG, 5433, "active", { ...awake(3, 41), used_by: uses("shop", "blog") }),
  holds("valkey-9", VALKEY, 6379, "reaped", { container: "asleep", used_by: uses("market", "shop") }),
  holds("rabbitmq-4", RABBIT, 5672, "active", { ...awake(1, 128), used_by: uses("shop", "blog") }),
  // wiki's folder is gone: it uses nothing, and no other stack uses this one.
  holds("mysql-8", "mysql:8", 3306, "reaped", { container: "asleep", used_by: uses("wiki") }),
];
/** What a reset or a delete of one would delete: its container and the volume its image asks for; the RabbitMQ writes to a folder of this machine too, which stays, so it is not emptied. */
const loses = (name: string, leaves: Any[] = []): Any => ({ answer: { op: "resetplan", instance: name, response: { ok: true, reset: {
  deletes: [{ what: "container", name: `shared.${name}` }, { what: "volume", name: `shared.${name}.data`, bytes: mb(39) }],
  ...(leaves.length ? { leaves } : {}), empty: !leaves.length } } } });
const ownerPlays = [
  { hold: true },
  ...owner.map((o: Any) => loses(o.name, o.name === "rabbitmq-4" ? [{ what: "folder", name: "/work/rabbit", why: "a folder of this machine" }] : [])),
  event(3600, "share.new", "analytics", { detail: "" }),
  event(480, "sleep", "postgres-18", { cause: { kind: "idle" } }),
  event(210, "wake", "analytics", { cause: { kind: "connection" } }), event(209, "ready", "analytics", { took: ms(230) }),
  event(181, "wake", "postgres-18", { cause: { kind: "dependency", by: "shop" } }), event(180, "ready", "postgres-18", { took: ms(250) }),
  { log: { instance: "postgres-18", line: "database system is ready to accept connections", time: ago(180) } },
  { frame: { topic: "logs", at: never, log: { instance: "postgres-18", line: "database system is ready to accept connections", time: ago(180) } } },
  stats([["postgres-18", 64, 0.3, 12], ["analytics", 41, 0.1, 3], ["rabbitmq-4", 128, 0.2, 1]]),
];
await Bun.write(`${here}/shared.ndjson`, lines([ownerIs(owner), ...ownerPlays]));

// Every state of States.png, each a container of its own: its name is the state it is in.
const states: [string, number, string, Any][] = [
  ["awake", 18, "active", awake(12, 64)],
  ["dozing", 17, "idle", { started_at: ago(900), idle_since: ago(40), ram: mb(40) }],
  ["asleep", 16, "reaped", {}],
  ["waking", 15, "booting", {}],
  ["crashing", 13, "crashing", { last_error: "exit status 1", restart_count: 2, restart_max: 5 }],
  ["waiting", 12, "booting", { waits_for: uses("market") }],
  ["off", 11, "reaped", { disabled: true }],
  ["failed", 9, "failed", { last_error: "data directory was initialized by another version", container: "stopped" }],
  // Its port is another program's: it was never started, so the engine has no word for it.
  ["unavailable", 14, "failed", { last_error: "the shared container postgres-14 is not available: its port 5432 on 127.0.0.1 is held by postgres (pid 812)" }],
  ["unknown", 8, "unknown", { container: "unknown" }],
];
const db = (n: string, tag: number) => shares("shop", n, `postgres:${tag}`, `postgres-${tag}`, 5432);
await Bun.write(`${here}/shop-states.ndjson`, lines([
  // The owner knows nothing of the last one: what a stack is told while doze's daemon for it is away.
  shopIs([app("api", "active", 84, 8080, []), ...states.map(([n, tag]) => db(n, tag)), db("restarting", 10),
    // Started without it: this stack's own daemon says why.
    { ...db("refused", 18), last_error: 'market uses the shared container "postgres-18" with other settings: POSTGRES_PASSWORD and command differ; write the settings as market has them, or give this one a name of its own, as in shared_name = "shop-postgres-18"' }]),
  { hold: true }, stats([["api", 84, 0.4, 1]]),
]));
await Bun.write(`${here}/shared-states.ndjson`, lines([
  ownerIs(states.map(([, tag, state, more]) => holds(`postgres-${tag}`, `postgres:${tag}`, 5432, state, { ...more, used_by: uses("market", "shop") }))),
  { hold: true }, stats([["postgres-18", 64, 0.3, 12], ["postgres-17", 40, 0, 0]]),
]));
