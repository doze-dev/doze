// The steps of the shared-containers proof about a change of a container that others use, and about data that a change or a
// deletion leaves behind: it is said, and it comes back.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { both, elsewhere, need, volumesOf, withZone, writing } from "./shared-acts";
import { Written } from "./shared-model";
import type { Database } from "./shared-stacks";
import type { Member, World } from "./shared-world";

const EIGHTEEN = "postgres-18";
const IMAGE = "postgres:18";

/** The container of the project `swap` has a name nobody had before, each time a step uses it. */
let fresh = 0;
const swapped = (more: Partial<Database> = {}): Database => ({ shared: IMAGE, as: `swap-${fresh}`, ...more }) as Database;

/** `swap` with a container that nobody used before. */
async function swap(w: World, more: Partial<Database>): Promise<Member> {
  const m = w.get("swap");
  fresh += 1;
  m.wrote = new Written(m.name);
  w.rewrite(m, swapped(more));
  await w.up(m, "-y");
  return m;
}

async function right(w: World): Promise<void> {
  const wrong = await w.check();
  need(wrong.length === 0, wrong.join("\n"));
}

const record = (w: World) => readFileSync(join(w.state("shared") ?? "/nonexistent", "shares.json"), "utf8");

/** Who a change is refused for, and what a person would be shown. */
async function shown(w: World, m: Member, ...flags: string[]): Promise<{ names: string[]; differs: unknown }> {
  const r = await w.in(m, "--json", "-y", "up", "api", ...flags);
  need(r.code !== 0, `${m.name} was let change it: ${r.out}${r.err}`);
  const differs = JSON.parse(r.out).error?.differs as { projects: { name: string }[] }[] | undefined;
  need(differs?.length === 1, `one container differs: ${r.out}`);
  return { names: (differs?.[0]?.projects ?? []).map((p) => p.name).sort(), differs };
}

export const CHANGES: Record<string, { title: string; run: (w: World) => Promise<void> }> = {
  "removed-and-back": {
    title: "a container with an unnamed volume deleted without its data, which is named, and is in the next one of the name",
    run: async (w) => {
      const m = await swap(w, { bare: true });
      await right(w);
      const name = `swap-${fresh}`;
      const [volume] = await volumesOf(w, name);
      await elsewhere(w, m, { own: m.port + 1000, bare: true }, async () => {
        const r = await w.must(m, "containers", "rm", name, "-y");
        need((r.out + r.err).includes(volume as string), `it names ${volume}: ${r.out}${r.err}`);
        need((await w.engine.ask("GET", `/volumes/${volume}`)).ok, `${volume} is not there any more`);
      });
      need((await volumesOf(w, name)).join() === volume, `it has another volume than ${volume}`);
      await right(w);
      await w.down(m);
    },
  },
  "out-of-sight": {
    title: "a volume named, renamed, and all of it back: each time doze up says what is not used, and the first rows return",
    run: async (w) => {
      const m = await swap(w, { bare: true });
      await right(w);
      const first = m.wrote;
      let last = first;
      const to = async (more: Partial<Database>, wrote: Written, says: string) => {
        if (wrote !== last) wrote.after(last);
        last = m.wrote = wrote;
        w.rewrite(m, swapped(more));
        const r = await w.in(m, "up", "api");
        const said = r.out + r.err;
        need(r.code === 0, said);
        need(said.includes(`starts without what is in ${says}`) && said.includes("to have it back"), `it says that ${says} is not used: ${said}`);
        await right(w);
        need(!(await w.must(m, "up", "api")).err.includes("starts without"), "it is said once");
      };
      const data = new Written(m.name);
      await to({}, data, "its unnamed volume at /var/lib/postgresql");
      await to({ volume: "store" }, new Written(m.name), 'volume "data"');
      data.runs += 1;
      await to({}, data, 'volume "store"');
      first.runs += 1;
      await to({ bare: true }, first, 'volume "data"');
      await w.down(m);
    },
  },
  "joined-since": {
    title: "somebody joins after the question was shown: the yes does not cover them, and nothing is stopped",
    run: async (w) => {
      const [a, b] = both(w);
      const was = b.db;
      w.rewrite(b, withZone(b, b.db.timezone ? undefined : "Asia/Kolkata"));
      const before = await shown(w, b);
      need(before.names.join() === "alpha", `alpha alone was shown: ${before.names}`);
      const m = w.get("swap");
      m.wrote = new Written(m.name);
      fresh += 1;
      // A database of its own in there, whoever was called so before.
      w.rewrite(m, { shared: IMAGE, as: EIGHTEEN, database: `swap_${fresh}` });
      await w.up(m, "-y");
      const kept = record(w);
      let now: Awaited<ReturnType<typeof shown>> | null = null;
      await writing(w, a, shown(w, b, "--change-shared-as", JSON.stringify(before.differs)).then((s) => void (now = s)));
      const seen = now as Awaited<ReturnType<typeof shown>> | null;
      need(seen?.names.join() === "alpha,swap", `both are shown now: ${seen?.names}`);
      need(record(w) === kept, "the record was changed for a refusal");
      await w.up(b, "--change-shared-as", JSON.stringify(seen?.differs));
      await right(w);
      w.rewrite(b, was);
      await w.up(b, "--change-shared");
      await w.up(a);
      // It lets go of it.
      await swap(w, {});
      need(!(await w.users(EIGHTEEN)).includes("swap"), "swap still counts as a user");
      await w.down(m);
    },
  },
  "no-such-image": {
    title: "beta changes the image for both to one there is not, while alpha writes: nothing is stopped, and nothing changed",
    run: async (w) => {
      const [a, b] = both(w);
      const was = b.db;
      await w.writes(a);
      const [kept, unsure] = [record(w), a.wrote.maybe.size];
      w.rewrite(b, { ...was, shared: "postgres:18-there-is-no-such", as: EIGHTEEN } as Database);
      await writing(
        w,
        a,
        w.in(b, "up", "api", "--change-shared").then((r) => {
          const said = r.out + r.err;
          need(r.code !== 0 && said.includes("is not changed") && said.includes("postgres:18-there-is-no-such"), `it says why: ${r.code}: ${said}`);
        }),
      );
      need(a.wrote.maybe.size === unsure, `a write of alpha failed: ${w.lastError}`);
      need(record(w) === kept, "the record was changed");
      w.rewrite(b, was);
      await w.up(a);
      await w.up(b);
    },
  },
};
