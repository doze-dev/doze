// An app and its disk image: how the two files of a release that hold it are made, and what is in them. Only a recipe
// that names an `app` uses this; the ticket Apple gives both is ticket.ts's.
import { lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, statSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { patience, type Patience, type Run, words } from "./apple";
import { sha256 } from "./manifest";
import type { App } from "./rules";

function must(run: Run, cmd: string[]) {
  const r = run(cmd);
  if (r.code !== 0) throw new Error(`\`${cmd.slice(0, 2).join(" ")}\` failed:\n${words(r)}`);
}

/** A temporary folder for as long as `use` runs. One that cannot be taken away is said, and is never the error: that is what
 * `use` threw. */
export function within<T>(name: string, use: (dir: string) => T): T {
  const dir = mkdtempSync(join(tmpdir(), name));
  try {
    return use(dir);
  } finally {
    try {
      rmSync(dir, { recursive: true, force: true });
    } catch (e) {
      console.log(`${dir} could not be taken away: ${(e as Error).message}`);
    }
  }
}

/** Unmounts the image at `there`. Something else on the Mac may look into a new volume for a moment (Spotlight, a scanner), and
 * then it is busy: it is asked again, and at last by force, which loses nothing since it is mounted read-only. It never throws. */
function unmount(run: Run, there: string, pause: Patience["pause"]) {
  let said = "";
  for (let tries = 1; tries <= 6; tries++) {
    try {
      const r = run(["hdiutil", "detach", "-quiet", ...(tries > 4 ? ["-force"] : []), there]);
      if (r.code === 0) return;
      said = words(r);
      if (tries < 6) pause(2_000);
    } catch (e) {
      // A Ctrl-C, while this is the clean-up of an earlier one.
      said = (e as Error).message;
    }
  }
  console.log(`${there} is still mounted (hdiutil detach -force ${there} unmounts it):\n${said}`);
}

/** The app at `path` as a zip. ditto keeps the links and the signature as they are. */
export function pack(run: Run, path: string, zip: string) {
  rmSync(zip, { force: true });
  must(run, ["ditto", "-c", "-k", "--keepParent", path, zip]);
}

/** The app out of its zip, into `into`; where it is then. */
export function unpack(run: Run, zip: string, into: string, app: App): string {
  mkdirSync(into, { recursive: true });
  must(run, ["ditto", "-x", "-k", zip, into]);
  return join(into, app.name);
}

/** A disk image of the app at `path` and a link to /Applications beside it, so that installing is a drag. */
export function image(run: Run, path: string, app: App, dmg: string) {
  within("image.", (stage) => {
    must(run, ["ditto", path, join(stage, app.name)]);
    symlinkSync("/Applications", join(stage, "Applications"));
    rmSync(dmg, { force: true });
    must(run, ["hdiutil", "create", "-quiet", "-volname", app.volume, "-srcfolder", stage, "-fs", "HFS+", "-format", "ULFO", "-ov", dmg]);
    must(run, ["hdiutil", "verify", "-quiet", dmg]);
  });
}

/** Everything under `path`, a line each: a link and where it leads, a file with its bytes' sha256 and whether it runs. */
export function listing(path: string, at = ""): string[] {
  return readdirSync(join(path, at)).sort().flatMap((name) => {
    const inside = at ? `${at}/${name}` : name;
    const s = lstatSync(join(path, inside));
    if (s.isSymbolicLink()) return [`${inside} -> ${readlinkSync(join(path, inside))}`];
    if (s.isDirectory()) return [`${inside}/`, ...listing(path, inside)];
    return [`${inside} ${s.mode & 0o111 ? "runs " : ""}${sha256(readFileSync(join(path, inside)))}`];
  });
}

/** Why the image does not hold what it should: the very app of the zip, the link, and nothing else. Mounted read-only in a
 * temporary folder, and not shown in Finder. */
export function imageHolds(run: Run, dir: string, app: App, pause: Patience["pause"] = patience.pause): string[] {
  return within("mounted.", (work) => {
    const there = join(work, "volume");
    mkdirSync(there);
    let mounted = false;
    try {
      must(run, ["hdiutil", "attach", "-quiet", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", there, join(dir, app.image)]);
      mounted = true;
      const names = readdirSync(there).filter((n) => !n.startsWith(".")).sort();
      const out: string[] = [];
      if (names.join() !== ["Applications", app.name].sort().join()) out.push(`${app.image} holds ${names.join(", ") || "nothing"}, not ${app.name} and the link to /Applications`);
      if (names.includes("Applications") && !lstatSync(join(there, "Applications")).isSymbolicLink()) out.push(`${app.image}: Applications is not a link`);
      if (names.includes(app.name)) {
        const [mine, its] = [listing(unpack(run, join(dir, app.zip), join(work, "zip"), app)), listing(join(there, app.name))];
        const differ = [...mine.filter((l) => !its.includes(l)), ...its.filter((l) => !mine.includes(l))];
        if (differ.length) out.push(`${app.name} in ${app.image} is not the one in ${app.zip}: ${differ.slice(0, 5).join("; ")}`);
      }
      return out;
    } finally {
      // An attach that was stopped half way may have mounted it.
      if (mounted || statSync(there).dev !== statSync(work).dev) unmount(run, there, pause);
    }
  });
}
