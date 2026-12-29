// Apple's ticket inside the app and the disk image. A program on its own cannot carry one, so a Mac asks Apple about it
// online; an app and an image can, and then open on a Mac that is offline too. The ticket for the app only exists once
// Apple has accepted it, and putting it in changes the app. So it goes in this order: Apple's yes to the programs and the app
// (apple.ts), the ticket into the app, a new zip and a new image of that app, Apple's yes to the image, its ticket into it.
// mac-build.json follows each step, and a run that was cut short goes on from the last one.
import { copyFileSync, renameSync } from "node:fs";
import { basename, join } from "node:path";
import { accepted, type Identity, type Patience, patience, type Run, signer, words } from "./apple";
import { image, pack, unpack, within } from "./bundle";
import { entry, type MacBuild, write } from "./manifest";
import type { App } from "./rules";

/** Apple's ticket put into the app or the image at `path`, and looked at there. The servers that hand it out may not have it
 * in the first moments after Apple's yes. */
function staple(run: Run, path: string, pause: Patience["pause"]) {
  for (const what of ["staple", "validate"]) {
    let r = run(["xcrun", "stapler", what, path]);
    for (let tries = 1; r.code !== 0 && what === "staple" && tries < 4; tries++) {
      console.log(`Apple's ticket for ${basename(path)} is not there yet: asking again in 15 s (${tries} of 3)`);
      pause(15_000);
      r = run(["xcrun", "stapler", what, path]);
    }
    if (r.code !== 0) throw new Error(`Apple's ticket could not be put into ${basename(path)} (stapler ${what}). Nothing was uploaded; the same command tries again, without building. It said:\n${words(r)}`);
  }
}

/** `made`, in place of the files of the same names in `dir`, and a manifest that says so. */
function replace(dir: string, m: MacBuild, made: string[], picture: NonNullable<MacBuild["apple"]>["image"]): MacBuild {
  if (!m.apple) throw new Error("these files are signed ad hoc");
  for (const path of made) copyFileSync(path, join(dir, `.${basename(path)}.new`));
  for (const path of made) renameSync(join(dir, `.${basename(path)}.new`), join(dir, basename(path)));
  const names = made.map((path) => basename(path));
  return write(dir, { ...m, files: m.files.map((f) => (names.includes(f.name) ? entry(dir, f.name) : f)), apple: { ...m.apple, image: picture } });
}

/** The app and the image in `dir` with their tickets. The image is made anew, so it is signed anew: by `who`. */
export function ticketed(run: Run, dir: string, m: MacBuild, app: App, profile: string, who?: Identity, pause: Patience["pause"] = patience.pause): MacBuild {
  if (!m.apple?.accepted) throw new Error("Apple has not accepted the app yet: it has no ticket");
  return within("ticket.", (work) => {
    if (!m.apple?.image) {
      if (!who) throw new Error("the disk image needs a certificate to sign it");
      const path = unpack(run, join(dir, app.zip), join(work, "app"), app);
      staple(run, path, pause);
      const [zip, dmg] = [join(work, app.zip), join(work, app.image)];
      pack(run, path, zip);
      image(run, path, app, dmg);
      signer(run, who).signImage(dmg, app.imageIdentifier);
      m = replace(dir, m, [zip, dmg], {});
    }
    const known = m.apple?.image ?? {};
    if (known.accepted) return m;
    const note = (submission?: string) => void (m = write(dir, { ...m, apple: { ...(m.apple as NonNullable<MacBuild["apple"]>), image: { submission } } }));
    const yes = accepted(run, profile, "the disk image", known.submission, (send) => send(join(dir, app.image)), note);
    const dmg = join(work, app.image);
    copyFileSync(join(dir, app.image), dmg);
    staple(run, dmg, pause);
    return replace(dir, m, [dmg], yes);
  });
}

/** Why the app or the image cannot be opened offline; empty when both have their ticket. */
export function withoutTicket(run: Run, paths: string[]): string[] {
  return paths.flatMap((path) => {
    const r = run(["xcrun", "stapler", "validate", path]);
    return r.code === 0 ? [] : [`${basename(path)} has no ticket of Apple's in it:\n${words(r)}`];
  });
}
