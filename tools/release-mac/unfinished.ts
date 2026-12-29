// A signed build that stopped before its files were done: a check that failed, a disk image that was busy, a Ctrl-C. What was
// compiled and signed is not thrown away. Its folder stays, target/release-mac/<tag>.unfinished.json says where it is, and
// the same command goes on in it: cargo finds everything built, and a program that was signed is not signed again, so macOS does not
// ask for the key again. All that comes after signing is made and checked anew. --rebuild begins afresh.
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { Run, Signer } from "./apple";
import { listing } from "./bundle";
import { sha256 } from "./manifest";
import { git } from "./preflight";

/** Whose build it is: another tag, commit or team does not go on with it. */
export type Whose = { tag: string; commit: string; team: string };

const SIGNED = "signatures";
/** What a second run finds in the folder; the rest is made again. */
const STAYS = ["src", "home", "cargo", SIGNED];
const noteOf = (out: string) => `${out}.unfinished.json`;
const parent = () => realpathSync(process.env.TMPDIR ?? "/tmp");

export const newWork = () => `${parent()}/dzr.`;

/** Writes down that the build in `work` can go on; false when nothing in it was signed, so that there is nothing to save. */
export function keep(out: string, work: string, whose: Whose): boolean {
  if (!existsSync(join(work, SIGNED)) || !readdirSync(join(work, SIGNED)).length) return false;
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(noteOf(out), `${JSON.stringify({ work, ...whose })}\n`);
  return true;
}

function noted(out: string): (Whose & { work: string }) | undefined {
  try {
    const v = JSON.parse(readFileSync(noteOf(out), "utf8"));
    // The folder is deleted later, so only one that this tool made is believed.
    return typeof v.work === "string" && /^dzr\.\w+$/.test(basename(v.work)) && dirname(v.work) === parent() ? v : undefined;
  } catch {
    return undefined;
  }
}

/** Takes an unfinished build away, with its note. */
export function forget(out: string) {
  const had = noted(out);
  if (had) rmSync(had.work, { recursive: true, force: true });
  rmSync(noteOf(out), { force: true });
}

/** The folder of an unfinished build of `whose`, ready to go on in; any other one is taken away. */
export function resume(out: string, whose: Whose): string | undefined {
  const had = noted(out);
  const src = had && join(had.work, "src");
  const same = had && src && had.tag === whose.tag && had.commit === whose.commit && had.team === whose.team && existsSync(src) && git(src, "rev-parse", "HEAD") === whose.commit && git(src, "status", "--porcelain") === "";
  if (!same) return void forget(out);
  for (const name of readdirSync(had.work)) if (!STAYS.includes(name)) rmSync(join(had.work, name), { recursive: true, force: true });
  rmSync(noteOf(out));
  return had.work;
}

/** A signer that keeps a copy in `work` of all it signs, and gives that copy when the same is to be signed again. */
export function remembering(run: Run, signer: Signer, work: string): Signer {
  const dir = join(work, SIGNED);
  const copy = (from: string, to: string) => {
    rmSync(to, { recursive: true, force: true });
    const r = run(["ditto", from, to]);
    if (r.code !== 0) throw new Error(`ditto could not copy ${basename(from)}: ${r.err.trim()}`);
  };
  return {
    ...signer,
    sign(program, identifier, entitlements) {
      const holds = statSync(program).isDirectory() ? listing(program).join("\n") : sha256(readFileSync(program));
      const saved = join(dir, sha256([identifier, entitlements ? readFileSync(entitlements, "utf8") : "", holds].join("\n")));
      if (existsSync(saved)) return copy(saved, program);
      signer.sign(program, identifier, entitlements);
      mkdirSync(dir, { recursive: true });
      copy(program, `${saved}.new`);
      renameSync(`${saved}.new`, saved);
    },
  };
}
