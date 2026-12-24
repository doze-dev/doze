// A throwaway container engine in a temporary folder, and the recipes' own texts as its containers run them.
import { spawn } from "bun";
import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

export type Said = { ok: boolean; out: string };
export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

let bad = 0;
export const failures = () => bad;
export function check(what: string, held: boolean, said = ""): void {
  if (!held) bad++;
  const more = said ? `  | ${said.replaceAll(/\s+/g, " ").slice(0, 240)}` : "";
  console.log(`  ${held ? "ok " : "BAD"} ${what}${more}`);
}

/** One recipe: what the container runs, and the texts of `setup` and `remove` as the container's shell gets them. */
export class Recipe {
  constructor(readonly text: string) {}

  static async read(file: string): Promise<Recipe> {
    const folder = process.env.RECIPES ?? join(import.meta.dir, "../../crates/doze-config/recipes");
    return new Recipe(await Bun.file(join(folder, file)).text());
  }

  /** What the container runs instead of the image's own command. */
  get starts(): string[] {
    const list = /^ {2}command = (\[[\s\S]*?\])$/m.exec(this.text)?.[1] ?? "[]";
    return JSON.parse(list.replace(/,\s*\]$/, "]"));
  }

  command(name: string): string {
    const line = new RegExp(`^ {4}${name} += (".*")$`, "m").exec(this.text)?.[1];
    if (line) return JSON.parse(line);
    const start = `    ${name} = <<-SH\n`;
    const from = this.text.indexOf(start) + start.length;
    const text = this.text.slice(from, this.text.indexOf("\n    SH\n", from));
    return `${text.replaceAll(/^ {6}/gm, "").replaceAll("$${", "${")}\n`;
  }
}

export class Engine {
  // Short: a socket's path has to fit in 104 bytes.
  private readonly dir = mkdtempSync(join(tmpdir(), "dzpg-"));
  private readonly run = join(this.dir, "r");
  private readonly assets: string;
  private readonly env: Record<string, string>;
  private readonly process: Bun.Subprocess;

  constructor(set: string) {
    this.assets = join(this.dir, "e", basename(set));
    mkdirSync(this.run);
    cpSync(set, this.assets, { recursive: true });
    this.env = {
      PATH: process.env.PATH ?? "",
      HOME: this.dir,
      TMPDIR: tmpdir(),
      DOCKER_HOST: `unix://${this.run}/docker.sock`,
    };
    const log = Bun.file(join(this.dir, "engine.log"));
    const program = ["doze-containerd", "doze-containersd"].map((n) => join(this.assets, n)).find((p) => existsSync(p));
    if (!program) throw new Error(`no engine in ${set}`);
    const flags = ["--data", join(this.dir, "d"), "--run", this.run, "--assets", this.assets, "--no-names", "--idle-exit-secs", "never"];
    this.process = spawn([program, ...flags], { env: this.env, stdout: log, stderr: log });
  }

  async up(): Promise<void> {
    for (let i = 0; i < 150 && !existsSync(join(this.run, "docker.sock")); i++) await sleep(100);
  }

  async docker(...args: string[]): Promise<Said> {
    const p = spawn(["docker", ...args], { env: this.env, stdout: "pipe", stderr: "pipe" });
    const [out, err] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
    return { ok: (await p.exited) === 0, out: (out + err).trim() };
  }

  /** A container of `image` that runs what the recipe says. */
  async start(name: string, image: string, port: number, recipe: Recipe): Promise<void> {
    const made = await this.docker("run", "-d", "--name", name, "-p", `127.0.0.1::${port}`, image, ...recipe.starts);
    if (!made.ok) throw new Error(made.out);
  }

  /** The port on 127.0.0.1 that leads to the container's `port`. */
  async port(name: string, port: number): Promise<number> {
    return Number((await this.docker("port", name, String(port))).out.split("\n")[0]?.split(":").pop());
  }

  async end(): Promise<void> {
    this.process.kill();
    await this.process.exited;
    // The engine's machine, by the exact pid of the one with this folder in its command.
    const ps = spawn(["ps", "-Aww", "-o", "pid=,command="], { stdout: "pipe" });
    for (const line of (await new Response(ps.stdout).text()).split("\n")) {
      const pid = /^\s*(\d+) /.exec(line)?.[1];
      if (pid && line.includes(`${this.assets}/doze-vmm --run ${this.run} `)) process.kill(Number(pid));
    }
    await sleep(500);
    rmSync(this.dir, { recursive: true, force: true });
  }
}
