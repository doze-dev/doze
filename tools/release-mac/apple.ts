// Apple's part of a release: the programs signed with the owner's Developer ID, and Apple's yes to them (notarisation).
//
// The build never signs and never knows who will. release-mac.ts asks here, once the programs are built and before they
// are packed, and these commands alone run with the owner's own HOME, where their keychain is. Two names come from the
// owner's shell. Files and messages of ours repeat the team id, and neither the certificate holder's name nor the login's:
//
//   DOZE_RELEASE_IDENTITY         the certificate: its team id or its SHA-1 (default: the recipe's `team`)
//   DOZE_RELEASE_NOTARY_PROFILE   what `xcrun notarytool store-credentials` was told to call the login
//
// They are not xtask's DOZE_SIGN_ID on purpose: that one, left in a shell, would sign every build made from it.
//
// A program on its own, or in a .tar.gz, cannot carry Apple's ticket as an app does (ticket.ts). Apple is sent the programs in a zip,
// keeps the answer by their hashes, and a Mac asks for it online.
import { closeSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { imageHolds, unpack, within } from "./bundle";
import { type MacBuild, sha256, write } from "./manifest";
import type { App, Program } from "./rules";
import { withoutTicket } from "./ticket";

export type Answer = { code: number; out: string; err: string };
/** Runs one of Apple's commands. `show`: what it prints goes to the terminal as it comes. `to`: a file that the command itself
 * writes what it prints into, so that it is there even if this program ends first. */
export type Run = (cmd: string[], show?: boolean, to?: string) => Answer;

/** The person pressed Ctrl-C. */
export class Stopped extends Error {
  constructor() {
    super("stopped. The same command goes on from the last step it finished");
  }
}

/** From here on a Ctrl-C ends what runs, and this program cleans up before it ends. Most of its time it waits for one of
 * Apple's commands, and hears of the key only from how that ended (`asOwner`); the listener is there so that it is not killed before. */
export const stoppable = () => void process.on("SIGINT", () => process.exit(130));

/** The real one. Nothing of the owner's shell but who they are and where their home is. */
export const asOwner: Run = (cmd, show = false, to) => {
  const env: Record<string, string> = { PATH: "/usr/bin:/bin:/usr/sbin:/sbin", LANG: "en_US.UTF-8" };
  for (const k of ["HOME", "USER", "LOGNAME", "TMPDIR"]) if (process.env[k]) env[k] = process.env[k] as string;
  const file = to === undefined ? undefined : openSync(to, "w");
  const r = Bun.spawnSync(cmd, { env, stdin: "ignore", stdout: file ?? (show ? "inherit" : "pipe"), stderr: show ? "inherit" : "pipe" });
  if (file !== undefined) closeSync(file);
  if (r.signalCode === "SIGINT") throw new Stopped();
  return { code: r.exitCode ?? 1, out: to === undefined ? (r.stdout?.toString() ?? "") : readFileSync(to, "utf8"), err: r.stderr?.toString() ?? "" };
};

/** A certificate by its SHA-1, which names one and says nothing about a person, and its team. */
export type Identity = { sha1: string; team: string };

const FIND = "security find-identity -v -p codesigning";

/** The one Developer ID Application certificate `wanted` names, with its private key in the keychain; or why not. */
export function identity(run: Run, wanted: string | undefined, team?: string): Identity | string {
  const name = wanted || team;
  if (!name) return `which certificate signs? Set DOZE_RELEASE_IDENTITY to its team id, the ten characters in brackets that this prints: ${FIND}`;
  const all = [...run(FIND.split(" ")).out.matchAll(/^\s*\d+\) ([0-9A-F]{40}) "Developer ID Application: .*\(([A-Z0-9]{10})\)"/gm)].map(([, sha1, team]) => ({ sha1, team }));
  // One certificate in two keychains is listed twice.
  const found = all.filter((c, i) => (c.sha1 === name.toUpperCase() || c.team === name) && all.findIndex((d) => d.sha1 === c.sha1) === i);
  if (found.length === 0) return `the keychain has no valid "Developer ID Application" certificate with its private key that DOZE_RELEASE_IDENTITY${wanted ? "" : ` (not set, so ${team})`} names. What it has: ${FIND}`;
  if (found.length > 1) return `DOZE_RELEASE_IDENTITY names ${found.length} certificates: set it to the SHA-1 of one, as this prints: ${FIND}`;
  if (team && found[0].team !== team) return `DOZE_RELEASE_IDENTITY names a certificate of team ${found[0].team}, and recipe.ts says releases are signed by ${team}`;
  return { sha1: found[0].sha1, team: found[0].team };
}

/** Why Apple would not take a submission; nothing when it would. It logs in and asks for the list of earlier submissions:
 * only Apple can say whether the login still holds and the agreements are signed. Nothing of the release is sent. */
export function loginRefusal(run: Run, profile: string | undefined): string | undefined {
  const store = "xcrun notarytool store-credentials notary --apple-id <your Apple ID> --team-id <team id>";
  if (!profile) return `DOZE_RELEASE_NOTARY_PROFILE is not set: it is the name the notary login was stored under. To store one: ${store}`;
  const r = run(["xcrun", "notarytool", "history", "--keychain-profile", profile, "--output-format", "json"]);
  return r.code === 0 ? undefined : `Apple's notary service was not reached with the login DOZE_RELEASE_NOTARY_PROFILE names. It said:\n${words(r)}\nTo store the login again: ${store}`;
}

/** Who signs in this run, and why it may not begin: known before the build, so an hour is not spent on files that cannot
 * be signed or that Apple would not take. `earlier`: this tag's whole files from a run before. Signed ones are not built
 * again (`keeps`), and only their disk image may still have to be signed; ad hoc ones never stand in for them. */
export function signing(run: Run, ask: { sign: boolean; upload: boolean }, team: string | undefined, earlier: MacBuild | undefined, names: { identity?: string; profile?: string }, app = false): { who?: Identity; keeps: boolean; why: string[] } {
  // Files that --sign made stay what they are in an upload, even while the recipe names no team. An app is always signed for an
  // upload: macOS refuses to open a downloaded one that is not.
  if (!ask.sign && !(ask.upload && (team || app || earlier?.apple))) return { keeps: true, why: [] };
  const done = earlier?.apple && (!team || earlier.apple.team === team) ? earlier.apple : undefined;
  const who = done && (!app || done.image) ? undefined : identity(run, names.identity, team ?? done?.team);
  const login = done?.accepted && (!app || done.image?.accepted) ? undefined : loginRefusal(run, names.profile);
  const why = [typeof who === "string" ? who : undefined, login].filter((w) => w !== undefined);
  return { who: typeof who === "string" ? undefined : who, keeps: done !== undefined, why };
}

export const words = (r: Answer) => (r.err.trim() || r.out.trim() || `nothing, and ended with ${r.code}`).split("\n").map((l) => `    ${l}`).join("\n");

/** Signs a program in place: with the hardened runtime always, so that what is tried ad hoc behaves as what is released. */
export type Signer = { team?: string; sign(program: string, identifier: string, entitlements?: string): void; signImage(dmg: string, identifier: string): void };

/** How the signer waits and asks: the tests' own there. */
export type Patience = { pause(ms: number): void; again(): boolean };
export const patience: Patience = {
  // A command, so that a Ctrl-C ends it like any other.
  pause: (ms) => void asOwner(["sleep", String(ms / 1000)]),
  // Without a terminal nobody can answer, so nobody is asked.
  again: () => process.stdin.isTTY === true && confirm("The build is still here. Try to sign again?"),
};

/** A signature that fails does not throw the build away: Apple's clock is asked a few times, and for the rest (a prompt
 * that was denied or missed, a locked keychain) the person is asked, while what was built waits. */
export const signer = (run: Run, who?: Identity, { pause, again }: Patience = patience): Signer => {
  const codesign = (path: string, identifier: string, runtime: string[], entitlements: string[] = []) => {
    const command = ["codesign", "--force", ...runtime, "--identifier", identifier, ...entitlements, ...(who ? ["--timestamp"] : []), "--sign", who?.sha1 ?? "-", path];
    for (let tries = 1; ; tries++) {
      const r = run(command);
      if (r.code === 0) return;
      const why = `codesign could not sign ${identifier}. It said:\n${words(r)}`;
      if (who && /timestamp/i.test(r.err) && tries < 4) {
        console.log(`${why}\nApple's timestamp server is asked again in 15 s (${tries} of 3)`);
        pause(15_000);
        continue;
      }
      console.log(why);
      if (!who || !again()) throw new Error(`${why}\nIf macOS asked for the key, it needs "Allow"; the keychain has to be unlocked, and the Mac online.`);
      tries = 0;
    }
  };
  return {
    team: who?.team,
    sign: (program, identifier, entitlements) => codesign(program, identifier, ["--options", "runtime"], entitlements ? ["--entitlements", entitlements] : []),
    // Nothing in an image runs as the image: it has no runtime to harden.
    signImage: (dmg, identifier) => codesign(dmg, identifier, []),
  };
};

/** What is signed: a program, or an app with all that is in it. */
export type Signed = Pick<Program, "name" | "identifier" | "entitlements">;

/** Why a program's, an app's or an image's signature is not the one it should have; empty when it is. Without a team: ad
 * hoc. */
export function faults(run: Run, p: Signed, path: string, team?: string): string[] {
  const kind = path.endsWith(".app") ? "app" : path.endsWith(".dmg") ? "image" : "program";
  const valid = run(["codesign", "--verify", ...(kind === "app" ? ["--deep"] : []), "--strict", path]);
  if (valid.code !== 0) return [`${p.name}: its signature is not valid:\n${words(valid)}`];
  // codesign describes a signature on its standard error, and prints the entitlements on its standard output.
  const said = run(["codesign", "--display", "--verbose=4", path]).err;
  const line = (key: string) => new RegExp(`^${key}=(.*)$`, "m").exec(said)?.[1];
  const flags = /^CodeDirectory .*flags=0x[0-9a-f]+\((.*?)\)/m.exec(said)?.[1].split(",") ?? [];
  const has = [...run(["codesign", "--display", "--entitlements", "-", "--xml", path]).out.matchAll(/<key>(.*?)<\/key>/g)].map((m) => m[1]).sort();
  const should = [...(p.entitlements ?? [])].sort();
  const out: string[] = [];
  if (kind !== "image" && !flags.includes("runtime")) out.push("it has no hardened runtime");
  if (line("Identifier") !== p.identifier) out.push(`its identifier is ${line("Identifier")}, not ${p.identifier}`);
  if (has.join() !== should.join()) out.push(`its entitlements are ${has.join(", ") || "none"}, not ${should.join(", ") || "none"}`);
  if (!team) {
    if (!flags.includes("adhoc")) out.push("it is not signed ad hoc");
  } else {
    if (line("TeamIdentifier") !== team) out.push(`its team is ${line("TeamIdentifier")}, not ${team}`);
    if (!line("Authority")?.startsWith("Developer ID Application: ")) out.push("it is not signed with a Developer ID Application certificate");
    // `Timestamp` is Apple's; a signature without one has `Signed Time`, by this Mac's clock.
    if (!line("Timestamp")) out.push("it has no secure timestamp");
  }
  return out.map((why) => `${p.name}: ${why}`);
}

/** The programs as files in `dir`, each under its own name: codesign and the notary read files. */
export function laidOut(programs: Program[], dir: string): string[] {
  mkdirSync(dir, { recursive: true });
  return programs.map((p) => {
    const path = join(dir, p.name.replace(/[^\w.-]+/g, "-"));
    writeFileSync(path, p.bytes, { mode: 0o755, flag: "wx" });
    return path;
  });
}

/** What of a release's files has a signature: its programs, and its app where it has one, from the files in `dir`. */
export type Contents = { dir: string; programs: Program[]; app?: App };

/** Each thing to be signed or notarised as a file in `into`. An app's own program is not one: its signature is over the whole
 * app, and does not hold outside it. */
export function parts(run: Run, { dir, programs, app }: Contents, into: string): { what: Signed; path: string }[] {
  const alone = programs.filter((p) => !p.inApp);
  const paths = laidOut(alone, into);
  return [...alone.map((what, i) => ({ what, path: paths[i] })), ...(app ? [{ what: app, path: unpack(run, join(dir, app.zip), into, app) }] : [])];
}

/** Why the programs may not be uploaded as signed by `team` and notarised; empty when they may. It asks about these very
 * bytes, on this Mac and online at Apple: mac-build.json beside them is not signed yet, so what it says of an earlier run proves nothing. */
export function doubts(run: Run, contents: Contents, team: string, pause: Patience["pause"] = patience.pause): string[] {
  return within("notarised.", (work) => {
    const { dir, app } = contents;
    const all = parts(run, contents, work);
    if (app) all.push({ what: { name: app.image, identifier: app.imageIdentifier }, path: join(dir, app.image) });
    const wrong = all.flatMap(({ what: p, path }) => {
      const wrong = faults(run, p, path, team);
      if (wrong.length) return wrong;
      // A yes of a moment ago may not have reached the servers that answer this.
      for (let tries = 1; ; tries++) {
        const r = run(["codesign", "--verify", "--strict", "--check-notarization", "-R=notarized", path]);
        if (r.code === 0) return [];
        if (tries === 3) return [`${p.name}: Apple does not confirm that it is notarised:\n${words(r)}`];
        pause(15_000);
      }
    });
    if (!app || wrong.length) return wrong;
    return [...withoutTicket(run, [join(work, app.name), join(dir, app.image)]), ...imageHolds(run, dir, app, pause)];
  });
}

/** Where Apple's receipt for the files `names` of `dir` is written, by what is in them: other files have another. */
export const receipt = (dir: string, m: MacBuild, names: string[]) => join(dir, `.sent-${sha256(m.files.filter((f) => names.includes(f.name)).map((f) => f.sha256).join("\n")).slice(0, 16)}.json`);

/** The submission a receipt names. Only a whole one counts: before the last byte has arrived Apple would never answer. */
function received(path: string): string | undefined {
  try {
    const { id, message } = JSON.parse(readFileSync(path, "utf8")) as { id?: string; message?: string };
    return /^Successfully uploaded/.test(message ?? "") ? id : undefined;
  } catch {
    return undefined;
  }
}

/** Apple's yes to one file, or an error when it is a no, or not yet. `note` writes the submission down as soon as Apple has
 * it, and that there is none after a no, so a run that was cut short at any point goes on from there. `file` is asked for the file only
 * when nothing was sent before. `receipt`: the file notarytool writes its answer to a submission into, so that one whose number
 * was not noted is found again. */
export function accepted(run: Run, profile: string, what: string, submission: string | undefined, file: (send: (path: string) => void) => void, note: (submission?: string) => void, receipt: string): { submission: string; accepted: string } {
  const tool = (args: string[], show?: boolean, to?: string) => run(["xcrun", "notarytool", ...args, "--keychain-profile", profile], show, to);
  const json = (r: Answer) => {
    try {
      return JSON.parse(r.out) as { id?: string; status?: string };
    } catch {
      return {};
    }
  };
  const again = "the same command goes on from here, without building or sending anything twice";
  let id = submission ?? received(receipt);
  if (id && !submission) note(id);
  if (!id) {
    console.log(`\nsending ${what} to Apple's notary service`);
    file((path) => {
      const sent = tool(["submit", path, "--output-format", "json"], false, receipt);
      id = json(sent).id;
      if (sent.code !== 0 || !id) rmSync(receipt, { force: true });
      if (sent.code !== 0 || !id) throw new Error(`Apple did not take ${what}. Nothing was uploaded; ${again}. It said:\n${words(sent)}`);
    });
    if (!id) throw new Error(`${what}: nothing was sent to Apple`);
    note(id);
  }
  console.log(`submission ${id}: waiting for Apple's answer on ${what} (minutes, as a rule; hours can happen to a new account). After Ctrl-C, ${again}`);
  tool(["wait", id], true);
  // `wait` prints for a person, and how it ends has not always told a yes from a no; `info` says which.
  const info = tool(["info", id, "--output-format", "json"]);
  const { status } = json(info);
  if (status === "Accepted") return { submission: id, accepted: new Date().toISOString().replace(/\.\d+Z$/, "Z") };
  if (status === "Invalid" || status === "Rejected") {
    const log = tool(["log", id]);
    // The receipt first: the note alone still says what was refused.
    rmSync(receipt, { force: true });
    note();
    throw new Error(`Apple refused ${what} (${status}). Nothing was uploaded. Its log:\n${log.out.trim() || words(log)}\nA mistake in the programs needs a new release. If it was something else, the same command asks Apple again, without building.`);
  }
  throw new Error(`Apple has not answered yet${status ? ` (${status})` : ""}. Nothing was uploaded; ${again}.${info.code === 0 ? "" : ` It said:\n${words(info)}`}`);
}

/** Apple's yes to the programs in the files of `dir`, and to the app if there is one, written into its mac-build.json. */
export function notarise(run: Run, dir: string, m: MacBuild, programs: () => Program[], profile: string, app?: App): MacBuild {
  if (!m.apple) throw new Error("these files are signed ad hoc: there is nothing to ask Apple");
  if (m.apple.accepted) {
    console.log(`Apple accepted these files before (${m.apple.accepted}, submission ${m.apple.submission})`);
    return m;
  }
  const { team } = m.apple;
  const now = (apple: MacBuild["apple"]) => write(dir, { ...m, apple });
  const zipped = (send: (path: string) => void) =>
    within("notary.", (work) => {
      parts(run, { dir, programs: programs(), app }, join(work, "programs"));
      const zip = join(work, `${m.tag.replaceAll("/", "-")}.zip`);
      const made = run(["ditto", "-c", "-k", join(work, "programs"), zip]);
      if (made.code !== 0) throw new Error(`ditto could not make the zip for Apple:\n${words(made)}`);
      send(zip);
    });
  const note = (submission?: string) => void now({ team, ...(submission && { submission }) });
  return now({ team, ...accepted(run, profile, "the programs", m.apple.submission, zipped, note, receipt(dir, m, m.files.map((f) => f.name))) });
}
