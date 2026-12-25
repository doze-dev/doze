// What the app's screens say (`doze-app said`), and what the commands and the daemon say beside it.

import { existsSync } from "node:fs";
import { join } from "node:path";

import { type World } from "./shared-world";
import { run, say, sleep } from "./sys";
import { lastScreen } from "./terminal";

type One = { name: string; word: string; why: string; pill: string; conns: string; address: string; recorded: boolean; used_by: { stack: string; runs: boolean; unwritten: boolean }[]; verbs: string[] };
type Said = { shared: One[]; stacks: { name: string; runs: boolean; services: { name: string; shared: string; word: string; why: string }[] }[]; list: { title: string; rows: string[] }[]; counts: string[] };
type Line = { at: number; said: Said };
/** What a step waits for the screens to say of one. */
export type Want = { word?: string; users?: string[]; runs?: string[]; /** Whose folders have no doze.hcl. */ unwritten?: string[]; gone?: boolean; recorded?: boolean; /** It was away, and is back. */ again?: boolean };

/** What an `up` or a `yes` led to: a question, or the data that is not used any more. */
export type Did = { question?: string; says?: string[]; without?: string[] };

/** The words of a state on the wire. */
const WORDS: Record<string, string> = { active: "awake", ready: "awake", idle: "awake", reaped: "asleep", asleep: "asleep", booting: "waking", crashed: "crashing" };

/** One that runs: somebody uses it, or nobody does and it is about to sleep. */
const AWAKE = ["awake", "dozing"];

export class Screens {
  wrong = 0;
  private child: ReturnType<typeof Bun.spawn> | null = null;
  private lines: Line[] = [];
  private answers: { act: string; took: number; ok: unknown; error: string | null }[] = [];

  constructor(
    private readonly app: string,
    private readonly world: World,
  ) {}

  get pid(): number {
    return this.child?.pid ?? 0;
  }

  async start(): Promise<void> {
    this.child = Bun.spawn([this.app, "said", "--home", this.world.home, "--doze", this.world.doze], { env: this.world.env, stdin: "pipe", stdout: "pipe", stderr: "inherit" });
    void this.read(this.child.stdout as ReadableStream<Uint8Array>);
    const until = performance.now() + 20_000;
    while (!this.lines.length) {
      if (performance.now() > until) throw new Error("the app says nothing");
      await sleep(50);
    }
  }

  private async read(from: ReadableStream<Uint8Array>): Promise<void> {
    let text = "";
    const decode = new TextDecoder();
    for await (const part of from) {
      text += decode.decode(part, { stream: true });
      const all = text.split("\n");
      text = all.pop() ?? "";
      for (const l of all) {
        const v = JSON.parse(l);
        if (v.said) this.lines.push({ at: Date.now(), said: v.said });
        else this.answers.push(v);
      }
    }
  }

  async stop(): Promise<void> {
    const child = this.child;
    if (!child) return;
    child.kill("SIGTERM");
    await child.exited;
    this.child = null;
  }

  /** The act a button is, with its question answered yes; `up STACK` stops at its question, and `yes STACK` answers that. */
  async act(line: string): Promise<Did> {
    const before = this.answers.length;
    (this.child?.stdin as import("bun").FileSink).write(`${line}\n`);
    const until = performance.now() + 120_000;
    while (this.answers.length === before) {
      if (performance.now() > until) throw new Error(`${line}: no answer`);
      await sleep(20);
    }
    const a = this.answers[before];
    if (a?.error) throw new Error(`${line}: ${a.error}`);
    say(`     ${line}: answered after ${a?.took} ms ${JSON.stringify(a?.ok)}`);
    return (a?.ok ?? {}) as Did;
  }

  private fits(l: Line, name: string, w: Want): boolean {
    const one = l.said.shared.find((s) => s.name === name);
    if (w.gone) return !one;
    if (!one) return false;
    const users = one.used_by.map((u) => u.stack).sort();
    const runs = one.used_by.filter((u) => u.runs).map((u) => u.stack).sort();
    const unwritten = one.used_by.filter((u) => u.unwritten).map((u) => u.stack).sort();
    return (!w.unwritten || `${unwritten}` === `${w.unwritten}`) && (!w.word || (w.word === "awake" ? AWAKE.includes(one.word) : one.word === w.word)) && (!w.users || `${users}` === `${w.users}`) && (!w.runs || `${runs}` === `${w.runs}`) && (!w.recorded || one.recorded);
  }

  /** `act`, then what the screens say of `name` until it is what is wanted, and whether the commands agree. */
  async step(title: string, name: string | null, want: Want, act: () => Promise<void>): Promise<void> {
    say(`\n== ${title}`);
    const first = this.lines.length;
    const from = Date.now();
    const daemon: { at: number; state: string }[] = [];
    let on = true;
    const asking = (async () => {
      while (on && name) {
        // When it was asked, not when it answered: a daemon that is busy answers late.
        const at = Date.now();
        const s = await this.world.shared(name).catch(() => null);
        const state = s ? (WORDS[s.state] ?? s.state) : "no answer";
        if (daemon.at(-1)?.state !== state) daemon.push({ at, state });
        await sleep(25);
      }
    })();
    await act();
    const acted = Date.now();
    const seen = () => {
      const now = this.lines.slice(first);
      if (!name) return true;
      const last = this.lines.at(-1);
      if (want.again) return now.some((l) => !this.awake(l, name)) && !!last && this.awake(last, name);
      return !!last && this.fits(last, name, want);
    };
    const until = performance.now() + 30_000;
    while (!seen() && performance.now() < until) await sleep(20);
    if (!seen()) this.fail(`the screens never said ${JSON.stringify(want)} of ${name}`);
    // What follows of itself: a stack asleep, a count.
    await sleep(6_000);
    on = false;
    await asking;
    if (name) this.times(name, from, acted, first, daemon);
    await this.compare();
  }

  private awake(l: Line, name: string): boolean {
    const w = l.said.shared.find((s) => s.name === name);
    return !!w && [...AWAKE, "asleep"].includes(w.word);
  }

  private times(name: string, from: number, acted: number, first: number, daemon: { at: number; state: string }[]): void {
    const words: { at: number; state: string }[] = [];
    for (const l of this.lines.slice(first)) {
      const one = l.said.shared.find((s) => s.name === name);
      const state = one ? one.word + (one.recorded ? " (record)" : "") : "gone";
      if (words.at(-1)?.state !== state) words.push({ at: l.at, state });
    }
    const line = (all: { at: number; state: string }[]) => all.map((w) => `${w.state} ${w.at - from}`).join(", ") || "as before";
    say(`     the act ended at ${acted - from} ms`);
    say(`     daemon:  ${line(daemon)}`);
    say(`     screens: ${line(words)}`);
  }

  private fail(what: string): void {
    this.wrong += 1;
    say(`  !! ${what}`);
  }

  /** The commands, now, beside the last thing the screens said; asked again for a moment, as both move. */
  private async compare(): Promise<void> {
    let found: string[] = [];
    for (let i = 0; i < 4; i++) {
      found = await this.differences();
      if (!found.length) return say("     the commands say the same");
      await sleep(1_000);
    }
    for (const f of found) this.fail(f);
  }

  /** What the live view draws on a terminal in its first seconds; `null` where no terminal can be made for it. */
  private async top(): Promise<string | null> {
    if (process.platform !== "darwin") return null;
    const view = `stty cols 200 rows 50; exec "${this.world.doze}" containers top`;
    const r = await run(["/bin/sh", "-c", `(sleep 4; printf q) | /usr/bin/script -q /dev/null /bin/sh -c '${view}'`], { env: { ...this.world.env, TERM: "xterm-256color" }, cwd: this.world.work, timeoutMs: 30_000 });
    return lastScreen(r.out);
  }

  private async differences(): Promise<string[]> {
    const env = this.world.env;
    const found: string[] = [];
    const ls = await run([this.world.doze, "containers", "ls", "-a", "-o", "json"], { env, cwd: this.world.work, timeoutMs: 60_000 });
    const said = this.lines.at(-1)?.said;
    if (ls.code !== 0 || !said) return [`doze containers ls ended with ${ls.code}: ${ls.err}`];
    const differ = (what: string, screens: unknown, command: unknown) => {
      if (`${screens}` !== `${command}`) found.push(`${what}: the screens say ${screens}, the command ${command}`);
    };
    const items = (JSON.parse(ls.out).items as { name: string; state: string; address?: string }[]).filter((i) => i.name.startsWith("shared."));
    const held = new Map(items.map((i) => [i.name.slice("shared.".length), i]));
    // The engine keeps one that is off as a container that ended.
    const inEngine = (w: string) => (AWAKE.includes(w) ? "awake" : w === "off" ? "exited" : w);
    differ("which there are", said.shared.map((s) => s.name).sort(), [...held.keys()].sort());
    for (const s of said.shared) {
      const i = held.get(s.name);
      if (!i) continue;
      differ(`${s.name} in doze containers`, inEngine(s.word), i.state);
      // While its daemon is away nobody serves it: the page has the record's address, the command none.
      const at = s.recorded ? undefined : s.address.replace("127.0.0.1", "localhost");
      differ(`${s.name}'s address in doze containers`, at, i.address);
    }
    const drawn = await this.top();
    if (drawn !== null) {
      const seen = [...new Set(drawn.match(/localhost:\d+/g) ?? [])].sort();
      differ("the addresses in doze containers top", seen, items.flatMap((i) => i.address ?? []).sort());
    }
    differ("the rows of the group Shared", said.list.find((g) => g.title === "Shared")?.rows.sort() ?? [], [...held.keys()].sort());
    differ("rows of a shared one elsewhere", said.list.filter((g) => g.title !== "Shared").flatMap((g) => g.rows).filter((n) => held.has(n) || n.startsWith("shared.")), []);
    for (const m of this.world.members.values()) {
      const st = said.stacks.find((x) => x.name === m.name);
      // One without a doze.hcl is no project to a command run in it.
      if (!st || !existsSync(join(m.dir, "doze.hcl"))) continue;
      const r = await run([this.world.doze, "status", "--json"], { env, cwd: m.dir, timeoutMs: 60_000 });
      const data = JSON.parse(r.out).data as { daemon: { running: boolean }; services: { name: string; word: string; shared?: string; conns: number; address: string }[] };
      differ(`whether ${m.name} runs`, st.runs, data.daemon.running);
      if (!m.up) continue;
      for (const c of data.services) {
        const on = st.services.find((x) => x.name === c.name);
        differ(`${m.name}'s ${c.name} in doze status`, on?.word, c.word);
        if (!c.shared) continue;
        const page = said.shared.find((s) => s.name === c.shared);
        differ(`which one ${m.name}'s ${c.name} is`, on?.shared, c.shared);
        differ(`${c.shared}'s page and ${m.name}'s doze status`, page?.word, c.word);
        differ(`the connections of ${c.shared}`, page?.conns, c.conns);
        differ(`the address of ${c.shared} in doze status`, page?.address, c.address);
      }
    }
    return found;
  }
}
