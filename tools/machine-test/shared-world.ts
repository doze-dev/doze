// The machine of the shared-containers proof: a throwaway doze home with its own containers engine, the projects in it,
// and what each of them wrote. Steps act on it (shared-steps.ts); `check` compares it with what every project reads back.

import { existsSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { type Answer, ask } from "./shared-control";
import { Engine } from "./shared-engine";
import { listen } from "./shared-port";
import { Written } from "./shared-model";
import { type Database, type Project, SECRET, shareName, writeProject } from "./shared-stacks";
import { alive, run, type Ran, say, sleep } from "./sys";

export type Member = Project & { db: Database; up: boolean; wrote: Written };

export class World {
  readonly members = new Map<string, Member>();
  /** What a project wrote into a database it does not use now, by project and database. */
  readonly kept = new Map<string, Written>();
  /** Every pid of a daemon seen: none may outlive the run. */
  readonly pids = new Set<number>();
  /** What `doze` printed that it may not: a value of a container's environment. */
  private readonly said: string[] = [];

  constructor(
    /** The doze every command is run with. */
    public doze: string,
    /** An older one; empty when there is none. */
    readonly old: string,
    readonly work: string,
    readonly home: string,
    readonly env: Record<string, string>,
    readonly engine: Engine,
    /** A doze-app that can draw off the screen; empty when there is none. */
    readonly app = "",
  ) {}

  add(name: string, port: number, db: Database): Member {
    const m: Member = { name, port, dir: join(this.work, name), db, up: false, wrote: new Written(name) };
    this.members.set(name, m);
    writeProject(m, db);
    return m;
  }

  get(name: string): Member {
    const m = this.members.get(name);
    if (!m) throw new Error(`no project ${name}`);
    return m;
  }

  /** The project's database is another one from now on. The caller says what is in it. */
  rewrite(m: Member, db: Database): void {
    m.db = db;
    writeProject(m, db);
  }

  /** `doze …` in a project. */
  async in(m: Member, ...argv: string[]): Promise<Ran> {
    const r = await run([this.doze, ...argv], { cwd: m.dir, env: this.env, timeoutMs: 180_000 });
    if ((r.out + r.err).includes(SECRET)) this.said.push(`doze ${argv.join(" ")} in ${m.name} printed a value of the environment`);
    this.remember();
    return r;
  }

  async must(m: Member, ...argv: string[]): Promise<Ran> {
    const r = await this.in(m, ...argv);
    if (r.code !== 0) throw new Error(`${m.name}: doze ${argv.join(" ")} ended with ${r.code}:\n${r.out}${r.err}`);
    return r;
  }

  async up(m: Member, ...more: string[]): Promise<void> {
    // A container that is new takes its engine's well-known port when that is free, and anything on this machine may use
    // it: held meanwhile, the container has one of its own from the start.
    const held = await listen(5432);
    try {
      await this.must(m, "up", "api", ...more);
    } finally {
      await held?.close();
    }
    m.up = true;
  }

  async down(m: Member): Promise<void> {
    await this.must(m, "down");
    m.up = false;
  }

  /** The state folder of the stack whose folder is called `name`. */
  state(name: string): string | null {
    const all = join(this.home, "projects");
    if (!existsSync(all)) return null;
    const own = readdirSync(all).find((d) => d.replace(/-[0-9a-f]{8}$/, "") === name);
    return own ? join(all, own) : null;
  }

  /** The pid a stack's daemon wrote, when that process lives. */
  pid(name: string): number | null {
    const file = join(this.state(name) ?? "/nonexistent", "run", "doze.pid");
    if (!existsSync(file)) return null;
    const pid = Number(readFileSync(file, "utf8").trim());
    return pid && alive(pid) ? pid : null;
  }

  log(name: string): string {
    const file = join(this.state(name) ?? "/nonexistent", "run", "doze.log");
    return existsSync(file) ? readFileSync(file, "utf8") : "";
  }

  /** How often a daemon of that stack has served. */
  served(name: string): number {
    return this.log(name).split("\n").filter((l) => l.includes(`serving ${name} on`)).length;
  }

  remember(): void {
    for (const name of ["shared", ...this.members.keys()]) {
      const pid = this.pid(name);
      if (pid) this.pids.add(pid);
    }
  }

  /** `op` asked of the shared daemon. */
  asked(op: string, db?: string, more?: object): Promise<Answer> {
    return ask(join(this.state("shared") ?? "/nonexistent", "run", "doze.admin.sock"), op, db, more);
  }

  /** The state of the shared container `name`, as its own daemon says it. */
  async shared(name: string): Promise<{ state: string; conns: number; used_by: string[] } | null> {
    const v = (await this.asked("status")).instances?.find((i) => i.name === name);
    return v ? { state: v.state, conns: v.conns ?? 0, used_by: (v.used_by ?? []).map((u) => u.name) } : null;
  }

  /** Waits until `name` is asleep. */
  async slept(name: string, seconds: number): Promise<void> {
    const until = performance.now() + seconds * 1000;
    let last = "";
    while (performance.now() < until) {
      last = JSON.stringify(await this.shared(name));
      if (last.includes('"state":"asleep"') || last.includes('"state":"reaped"')) return;
      await sleep(250);
    }
    throw new Error(`${name} did not sleep within ${seconds}s: ${last}`);
  }

  /** Puts `name` to sleep once nobody is connected, without the two minutes it waits by itself. */
  async sleeps(name: string): Promise<void> {
    const until = performance.now() + 20_000;
    while ((await this.shared(name))?.conns) {
      if (performance.now() > until) throw new Error(`somebody stays connected to ${name}`);
      await sleep(100);
    }
    const said = await this.asked("sleep", name);
    if (!said.ok) throw new Error(`${name} was not put to sleep: ${said.error}`);
    await this.slept(name, 40);
  }

  /** Where the shared `name` is reached, as its own daemon says it: a name when that has names on. */
  async told(name: string): Promise<string> {
    const v = (await this.asked("status")).instances?.find((i) => i.name === name);
    return v?.domain || v?.endpoint || "nowhere";
  }

  /** The port the shared `name` was given on 127.0.0.1. */
  port(name: string): number {
    const record = readFileSync(join(this.state("shared") ?? "/nonexistent", "shares.json"), "utf8");
    return (JSON.parse(record) as Record<string, { port: number }>)[name]?.port ?? 0;
  }

  /** Whether each project's database can be read from here, past the apps: what fails in an app and not here is the app's. */
  async doors(): Promise<string[]> {
    const said: string[] = [];
    for (const m of this.members.values()) {
      const name = shareName(m.db);
      if (!m.up || !name) continue;
      const sql = new Bun.SQL(`postgres://postgres:${SECRET}@127.0.0.1:${this.port(name)}/${m.db.database ?? m.name}?sslmode=disable`, { max: 1, connectionTimeout: 20 });
      const got = await sql`SELECT count(*)::int AS n FROM rows`.then((r) => `${r[0].n} rows`, String);
      await sql.end().catch(() => {});
      said.push(`${m.name} in ${name}, from here: ${got}`);
    }
    return said;
  }

  /** The projects the shared daemon says use `name`. */
  async users(name: string): Promise<string[]> {
    return ((await this.shared(name))?.used_by ?? []).sort();
  }

  /** One row written through the project's app. `false`: what became of it is not known. */
  async write(m: Member): Promise<boolean> {
    const id = m.wrote.next();
    m.wrote.maybe.add(id);
    try {
      const r = await fetch(`http://127.0.0.1:${m.port}/write?id=${id}`, { method: "POST", signal: AbortSignal.timeout(60_000), keepalive: false });
      if (!r.ok) {
        this.lastError = await r.text();
        // Its task makes both before the app starts: an app that finds none was let in before its task ended.
        if (/does not exist/.test(this.lastError)) this.early.push(`${m.name}'s app was let in before its task: ${this.lastError}`);
        return false;
      }
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
    m.wrote.maybe.delete(id);
    m.wrote.sure.add(id);
    return true;
  }
  lastError = "";
  private readonly early: string[] = [];

  /** One row, tried again for as long as things may take to be back. */
  async writes(m: Member, seconds = 90): Promise<void> {
    const until = performance.now() + seconds * 1000;
    while (!(await this.write(m))) {
      if (performance.now() > until) throw new Error(`${m.name} cannot write: ${this.lastError}`);
      await sleep(500);
    }
  }

  async read(m: Member, seconds = 90): Promise<{ rows: string[]; runs: number; seeds: number }> {
    const until = performance.now() + seconds * 1000;
    for (;;) {
      let why: string;
      try {
        const r = await fetch(`http://127.0.0.1:${m.port}/rows`, { signal: AbortSignal.timeout(60_000), keepalive: false });
        if (r.ok) return (await r.json()) as { rows: string[]; runs: number; seeds: number };
        why = await r.text();
      } catch (e) {
        why = String(e);
      }
      if (performance.now() > until) throw new Error(`${m.name} cannot read: ${why}`);
      await sleep(500);
    }
  }

  /** Every project that is up reads back exactly what it wrote; then each writes one more row. */
  async check(): Promise<string[]> {
    const wrong: string[] = [];
    for (const m of this.members.values()) {
      if (!m.up) continue;
      const { rows, runs, seeds } = await this.read(m);
      wrong.push(...m.wrote.judge(rows, runs, seeds));
      await this.writes(m);
    }
    wrong.push(...this.early.splice(0), ...this.loops(), ...this.leaks());
    // It would take its turn at the names service of the machine, which is in use.
    for (const who of ["shared", ...this.members.keys()]) if (/ names: /.test(this.log(who))) wrong.push(`the daemon of ${who} has names on`);
    this.remember();
    return wrong;
  }

  /** What the apps that never let go saw too early. */
  private loops(): string[] {
    const found: string[] = [];
    for (const m of this.members.values()) {
      const file = join(m.dir, "loop.early");
      if (!existsSync(file)) continue;
      const lines = readFileSync(file, "utf8").trim().split("\n");
      found.push(`${m.name}'s loop was let in before its task ${lines.length} times: ${lines[0]}`);
      rmSync(file);
    }
    return found;
  }

  /** The value of the containers' environment, looked for in what was printed and in every file of the home but the 0600
   * record that keeps it. */
  private leaks(): string[] {
    const record = join(this.state("shared") ?? "/nonexistent", "shares.json");
    const found = this.said.splice(0);
    const look = (dir: string) => {
      for (const e of readdirSync(dir, { withFileTypes: true })) {
        const at = join(dir, e.name);
        if (at === record || at === join(this.home, "containers")) continue;
        if (e.isDirectory()) look(at);
        else if (e.isFile() && readFileSync(at, "latin1").includes(SECRET)) found.push(`${at} holds a value of the environment`);
      }
    };
    look(this.home);
    for (const m of this.members.values()) if (existsSync(join(m.dir, ".doze"))) look(join(m.dir, ".doze"));
    return found;
  }

  /** Stops everything this run started, by pid, and says what did not go. */
  async end(): Promise<void> {
    this.remember();
    const lives = () => [...this.pids].filter(alive);
    for (const pid of lives()) process.kill(pid, "SIGTERM");
    const until = performance.now() + 40_000;
    while (lives().length && performance.now() < until) await sleep(200);
    for (const pid of lives()) {
      say(`  daemon ${pid} did not stop: killed`);
      process.kill(pid, "SIGKILL");
    }
    await this.engine.stop();
  }
}
