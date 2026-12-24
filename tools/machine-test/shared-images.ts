// Shared containers that are no database, for the shared-containers proof: doze knows nothing of what an image is, so a web
// server and a message broker are shared as a Postgres is. Two projects ask for the same three and need nothing else.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { join } from "node:path";
import type { World } from "./shared-world";
import { run } from "./sys";

const SHARED = [
  { block: "web", image: "nginx:alpine", port: 80, name: "nginx-alpine", says: "GET / HTTP/1.0\r\n\r\n", hears: /200 OK/ },
  { block: "cache", image: "valkey/valkey:9", port: 6379, name: "valkey-9", says: "INCR visits\r\n", hears: /^:\d+/ },
  { block: "queue", image: "rabbitmq:4", port: 5672, name: "rabbitmq-4", says: "AMQP\0\0\x09\x01", hears: /RabbitMQ/ },
];

export const IMAGES = SHARED.map((s) => s.image);

function hcl(name: string): string {
  const blocks = SHARED.map((s) => `container "${s.block}" {\n  image  = "${s.image}"\n  port   = ${s.port}\n  shared = true\n}\n`);
  return `stack = "${name}"\n\ndefaults {\n  names = false\n}\n\n${blocks.join("\n")}`;
}

/** What the program at `port` answers to `says`. */
function heard(port: number, says: string): Promise<string> {
  return new Promise((done, failed) => {
    const c = connect(port, "127.0.0.1", () => c.write(says, "latin1"));
    c.setTimeout(120_000, () => c.destroy(new Error(`no answer on ${port}`)));
    c.once("error", failed);
    c.once("close", () => done(""));
    c.once("data", (b) => {
      done(b.toString("latin1"));
      c.destroy();
    });
  });
}

export async function others(w: World): Promise<void> {
  const names = ["delta", "epsilon"];
  const dirs = names.map((n) => join(w.work, n));
  for (const [i, dir] of dirs.entries()) {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "doze.hcl"), hcl(names[i] as string));
  }
  const doze = async (dir: string, ...argv: string[]) => {
    const r = await run([w.doze, ...argv], { cwd: dir, env: w.env, timeoutMs: 180_000 });
    for (const n of names) {
      const pid = w.pid(n);
      if (pid) w.pids.add(pid);
    }
    if (r.code !== 0) throw new Error(`doze ${argv.join(" ")} in ${dir}: ${r.code}: ${r.out}${r.err}`);
    return r.out;
  };
  await Promise.all(dirs.map((d) => doze(d, "up")));
  const visits: number[] = [];
  for (const s of SHARED) {
    const users = await w.users(s.name);
    if (users.join() !== names.join()) throw new Error(`${s.name} is used by ${users}`);
    for (const dir of dirs) {
      const said = await heard(w.port(s.name), s.says);
      if (!s.hears.test(said)) throw new Error(`${s.name} answered ${JSON.stringify(said)}`);
      if (s.block === "cache") visits.push(Number(said.slice(1)));
      const status = await doze(dir, "status", "--json");
      if (!status.includes(`:${w.port(s.name)}`)) throw new Error(`${s.name}'s address is not in ${dir}'s status`);
    }
  }
  // The same one, and not one each.
  if (visits[1] !== (visits[0] ?? 0) + 1) throw new Error(`two projects counted ${visits} in one Valkey`);
  await Promise.all(dirs.map((d) => doze(d, "down")));
  const kept = JSON.parse(readFileSync(join(w.state("shared") as string, "shares.json"), "utf8"));
  if (!SHARED.every((s) => s.name in kept)) throw new Error("one that nobody runs is not on the record any more");
}
