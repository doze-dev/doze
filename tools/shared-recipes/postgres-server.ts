// One Postgres server with the recipe's texts, and the ways in.
import { SQL } from "bun";
import { type Engine, type Recipe, type Said, sleep } from "./engine";

/** One server, with the ways in: a project's command, a client from outside, and the superuser from inside. */
export class Server {
  private port = 0;
  readonly setup: string;
  readonly remove: string;
  /** Whether projects may make users: more to try. */
  readonly makesUsers: boolean;

  constructor(
    private readonly engine: Engine,
    readonly name: string,
    private readonly recipe: Recipe,
  ) {
    this.setup = recipe.command("setup");
    this.remove = recipe.command("remove");
    this.makesUsers = / LOGIN CREATEROLE/.test(recipe.text);
  }

  async start(image: string): Promise<void> {
    await this.engine.start(this.name, image, 5432, this.recipe);
    await this.ready();
  }

  async ready(): Promise<void> {
    for (let i = 0; i < 240; i++) {
      if ((await this.engine.docker("exec", this.name, "pg_isready", "-h", "127.0.0.1", "-U", "postgres")).ok) {
        this.port = await this.engine.port(this.name, 5432);
        return;
      }
      await sleep(250);
    }
    throw new Error(`${this.name} is not ready`);
  }

  async restart(): Promise<void> {
    await this.engine.docker("restart", this.name);
    await this.ready();
  }

  /** A project's command, as doze runs it; `path` is a folder whose programs come first. */
  run(text: string, project: string, path = ""): Promise<Said> {
    return this.engine.docker("exec", "-e", `STACK=${project}`, "-e", `PASSWORD=${project}pw`, this.name, "/bin/sh", "-c", path ? `export PATH=${path}:$PATH\n${text}` : text);
  }

  /** `text` as it is, from inside. */
  shell(text: string, ...args: string[]): Promise<Said> {
    return this.engine.docker("exec", this.name, "/bin/sh", "-c", text, "sh", ...args);
  }

  async stop(): Promise<void> {
    await this.engine.docker("stop", this.name);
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
    return (await this.engine.docker("exec", this.name, "psql", "-XqAt", "-U", "postgres", "-d", database, "-c", sql)).out;
  }
}
