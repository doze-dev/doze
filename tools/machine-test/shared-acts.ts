// What the steps of the shared-containers proof are made of: waiting, writing meanwhile, and a project that has another
// database for a while.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Written } from "./shared-model";
import { type Database, PAUSE, shareName } from "./shared-stacks";
import type { Member, World } from "./shared-world";
import { say, sleep } from "./sys";

export const both = (w: World): [Member, Member] => [w.get("alpha"), w.get("beta")];

export function need(ok: boolean, why: string): void {
  if (!ok) throw new Error(why);
}

/** Until the last thing that each project's journal says is that its app went to sleep. */
export async function asleep(w: World, names: string[]): Promise<void> {
  const sleeps = (name: string) => {
    const file = join(w.state(name) as string, "run", "journal.jsonl");
    return readFileSync(file, "utf8").trimEnd().split("\n").at(-1)?.includes('"kind":"sleep"') === true;
  };
  await until(`the apps of ${names.join(" and ")} sleep`, 60, () => names.every(sleeps));
}

export async function until(what: string, seconds: number, ok: () => boolean | Promise<boolean>): Promise<void> {
  const end = performance.now() + seconds * 1000;
  while (!(await ok())) {
    need(performance.now() < end, `${what}: not within ${seconds}s`);
    await sleep(100);
  }
}

/** Writes through `m` for as long as `during` takes; every answer is on the record. */
export async function writing(w: World, m: Member, during: Promise<void>): Promise<void> {
  let on = true;
  const done = during.finally(() => {
    on = false;
  });
  let sent = 0;
  const loop = (async () => {
    while (on) {
      sent += 1;
      await w.write(m);
      await sleep(PAUSE);
    }
  })();
  await Promise.all([done, loop]);
  say(`    ${m.name} sent ${sent} rows meanwhile`);
}

/** The volumes that the one container with `part` in its name mounts. */
export async function volumesOf(w: World, part: string): Promise<string[]> {
  const all = JSON.parse((await w.engine.ask("GET", "/containers/json?all=1")).text) as { Id: string; Names: string[] }[];
  const its = all.filter((c) => c.Names.some((n) => n.includes(part)));
  need(its.length === 1, `one container is ${part}: ${JSON.stringify(all.map((c) => c.Names))}`);
  const c = JSON.parse((await w.engine.ask("GET", `/containers/${its[0]?.Id}/json`)).text) as { Mounts: { Type: string; Name?: string }[] };
  return c.Mounts.flatMap((m) => (m.Type === "volume" && m.Name ? [m.Name] : [])).sort();
}

/** `m`'s database, its container with this time zone in its environment. */
export function withZone(m: Member, timezone?: string): Database {
  return { ...m.db, timezone };
}

/** `m`'s database is another one for a while. What either holds is kept while the other is used, so both are on the
 * record. A migration runs each time the database is another one than the last time. `meanwhile` is before it is back. */
export async function elsewhere(w: World, m: Member, there: Database, meanwhile: () => Promise<void> = async () => {}): Promise<void> {
  const [here, kept] = [m.db, m.wrote];
  const place = `${m.name} ${JSON.stringify(there)}`;
  const before = w.kept.get(place);
  const other = before ?? new Written(m.name);
  if (before) other.runs += 1;
  other.after(kept);
  w.kept.set(place, other);
  w.rewrite(m, there);
  const pid = w.pid(m.name);
  const refused = await w.in(m, "up", "api");
  need(refused.code === 9, `with no terminal it asks for -y: ${refused.code}: ${refused.err}`);
  need(/is kept/.test(refused.err), `it says what is kept: ${refused.err}`);
  need(w.pid(m.name) === pid, "nothing was stopped for a question nobody answered");
  m.wrote = other;
  await w.up(m, "-y");
  const was = shareName(here);
  if (was) need(!(await w.users(was)).includes(m.name), `${m.name} still counts as a user of ${was}`);
  const wrong = await w.check();
  need(wrong.length === 0, wrong.join("\n"));
  await meanwhile();
  kept.after(other);
  kept.runs += 1;
  w.rewrite(m, here);
  m.wrote = kept;
  await w.up(m, "-y");
}
