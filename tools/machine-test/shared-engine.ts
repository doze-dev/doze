// A containers engine of the shared-containers proof's own: its data, its socket and its VM are under the proof's doze
// home, it is started by hand (no launchd job), and only the pids this file started are ever stopped.

import { existsSync, mkdirSync, openSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { alive, run, say, sleep } from "./sys";

export class Engine {
  private child: ReturnType<typeof Bun.spawn> | null = null;
  /** The VM helpers its daemons started: they end with it, and none may be left. */
  private readonly helpers = new Set<number>();

  constructor(
    readonly home: string,
    private readonly set: string,
    private readonly env: Record<string, string>,
  ) {}

  /** Its own socket: `<home>/containers/run`, where this home's doze looks for it. The proof's home is short enough. */
  get socket(): string {
    return join(this.home, "containers", "run", "engine.sock");
  }

  /** Whether it refuses to sleep a container that somebody works in, when it is asked to: 0.1.11 and later. */
  get asksWhetherUsed(): boolean {
    const { engine } = JSON.parse(readFileSync(join(this.set, "manifest.json"), "utf8")) as { engine: string };
    return Bun.semver.order(engine.split("-")[0] as string, "0.1.11") >= 0;
  }

  /** Its daemon, by the name this set has it under: `daemon_in` of doze-containers-client. */
  private daemon(): string {
    const names = ["doze-containerd", "doze-containersd"].map((n) => join(this.set, n));
    return names.find((path) => existsSync(path)) ?? names[0];
  }

  get docker(): string {
    return join(this.home, "containers", "run", "docker.sock");
  }

  async start(): Promise<void> {
    if (this.socket.length > 103) throw new Error(`${this.socket} is too long for a socket`);
    mkdirSync(join(this.home, "containers"), { recursive: true });
    const log = openSync(join(this.home, "containers", "daemon.out"), "a");
    this.child = Bun.spawn(
      [this.daemon(), "--home", this.home, "--assets", this.set, "--no-names", "--idle-exit-secs", "never"],
      { env: this.env, stdin: "ignore", stdout: log, stderr: log },
    );
    const until = performance.now() + 60_000;
    while (performance.now() < until) {
      if (this.child.exitCode !== null) throw new Error(`the engine ended: see ${this.home}/containers/daemon.out`);
      if (existsSync(this.docker) && (await this.ask("GET", "/_ping")).ok) return;
      await sleep(200);
    }
    throw new Error("the engine did not answer within 60s");
  }

  /** SIGKILL, as a crash is; its VM helper goes with it, or is killed. */
  async kill(): Promise<void> {
    const child = this.child;
    if (!child) return;
    await this.note();
    child.kill("SIGKILL");
    await child.exited;
    this.child = null;
    await this.helpersGone();
  }

  async stop(): Promise<void> {
    const child = this.child;
    if (!child) return;
    await this.note();
    child.kill("SIGTERM");
    const ended = await Promise.race([child.exited.then(() => true), sleep(30_000).then(() => false)]);
    if (!ended) {
      say("  the engine did not stop within 30s: killed");
      child.kill("SIGKILL");
      await child.exited;
    }
    this.child = null;
    await this.helpersGone();
  }

  private async note(): Promise<void> {
    const pid = this.child?.pid;
    if (!pid) return;
    const kids = await run(["pgrep", "-P", String(pid)]);
    for (const k of kids.out.split("\n")) if (k.trim()) this.helpers.add(Number(k));
  }

  private async helpersGone(): Promise<void> {
    const until = performance.now() + 5_000;
    while ([...this.helpers].some(alive) && performance.now() < until) await sleep(100);
    for (const pid of this.helpers) if (alive(pid)) process.kill(pid, "SIGKILL");
    this.helpers.clear();
  }

  /** A request on its Docker socket. */
  async ask(method: string, path: string): Promise<{ ok: boolean; status: number; text: string }> {
    try {
      const r = await fetch(`http://engine${path}`, { method, unix: this.docker });
      return { ok: r.ok, status: r.status, text: await r.text() };
    } catch (e) {
      return { ok: false, status: 0, text: String(e) };
    }
  }

  async pull(image: string): Promise<void> {
    if ((await this.ask("GET", `/images/${encodeURIComponent(image)}/json`)).ok) return;
    const [name, tag] = image.split(":");
    say(`  pulling ${image}`);
    const r = await this.ask("POST", `/images/create?fromImage=${name}&tag=${tag}`);
    if (!r.ok || r.text.includes('"error"')) throw new Error(`pulling ${image}: ${r.text.slice(-400)}`);
  }
}
