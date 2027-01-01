// An app from its signed build to a release's two files with Apple's ticket in them, and every place it can stop on the way.
import { afterAll, describe, expect, spyOn, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { asOwner, doubts, faults, notarise, receipt, type Run, signer } from "./apple";
import { image, imageHolds, pack, unpack } from "./bundle";
import { FakeApple, SHA1, TEAM, temp } from "./fake";
import { differences, entry, MANIFEST, type MacBuild, mismatches, parse, replace, write } from "./manifest";
import { kept } from "./release-mac";
import type { App, Program } from "./rules";
import { ticketed } from "./ticket";

const quiet = spyOn(console, "log").mockImplementation(() => {});
afterAll(() => quiet.mockRestore());

const app: App = { name: "Thing.app", zip: "Thing.app.zip", image: "Thing-1.2.3.dmg", volume: "thing", identifier: "dev.doze.thing", imageIdentifier: "dev.doze.thing.image" };
const who = { sha1: SHA1, team: TEAM };
const none = () => {};

/** What a build signed by `who` leaves: the app in its zip and its image, a program, and the manifest. */
function built(apple: FakeApple) {
  const [dir, made] = [temp(), join(temp(), app.name)];
  mkdirSync(join(made, "Contents/MacOS"), { recursive: true });
  writeFileSync(join(made, "Contents/MacOS/thing"), "the program");
  chmodSync(join(made, "Contents/MacOS/thing"), 0o755);
  const s = signer(apple.run, who);
  s.sign(made, app.identifier);
  pack(apple.run, made, join(dir, app.zip));
  image(apple.run, made, app, join(dir, app.image));
  s.signImage(join(dir, app.image), app.imageIdentifier);
  writeFileSync(join(dir, "tool"), "a tool");
  s.sign(join(dir, "tool"), "dev.doze.tool");
  const programs = (): Program[] => [
    { name: "tool", bytes: readFileSync(join(dir, "tool")), newestMacos: "26.0", identifier: "dev.doze.tool" },
    { name: "thing, in the app", bytes: Buffer.from("the program"), newestMacos: "26.0", identifier: app.identifier, inApp: true },
  ];
  const m = { ...parse(readFileSync(join(import.meta.dir, "fixtures/mac-build.json"), "utf8")), apple: { team: TEAM }, files: ["tool", app.zip, app.image].map((n) => entry(dir, n)) };
  write(dir, m);
  const saved = () => parse(readFileSync(join(dir, MANIFEST), "utf8"));
  /** What the tool does for --sign, from what is on the disk. */
  const go = (by: typeof who | undefined = who) => ticketed(apple.run, dir, notarise(apple.run, dir, saved(), programs, "notary", app), app, "notary", by, none);
  return { dir, saved, go, programs, doubts: () => doubts(apple.run, { dir, programs: programs(), app }, TEAM, none) };
}
const wanted = (m: MacBuild) => mismatches(m, { ...m, files: m.files.map((f) => f.name), checks: [], team: TEAM, image: true });

describe("an app", () => {
  test("goes to Apple with the programs, then its image alone; both end with a ticket, and the manifest is theirs", () => {
    const apple = new FakeApple();
    const b = built(apple);
    expect(wanted(b.saved())).toEqual(["Apple has not accepted its programs (they are not notarised)"].map((w) => expect.stringContaining(w)));
    b.go();
    expect(apple.sent).toEqual([["Thing.app", "tool"], [app.image]]);
    expect(differences(b.saved(), b.dir)).toEqual([]);
    expect(wanted(b.saved())).toEqual([]);
    expect(b.doubts()).toEqual([]);
    // The app in the image is the one with the ticket, not the one before it.
    const mounted = temp();
    apple.run(["hdiutil", "attach", "-mountpoint", mounted, join(b.dir, app.image)]);
    expect(apple.run(["xcrun", "stapler", "validate", join(mounted, app.name)]).code).toBe(0);
  });
  test("done once, asks nothing more", () => {
    const apple = new FakeApple();
    const b = built(apple);
    b.go();
    apple.log = [];
    b.go(undefined);
    expect(apple.log).toEqual([]);
  });
  test("whose image waits for Apple goes on there: no new image, no new submission, no certificate", () => {
    const apple = new FakeApple();
    const b = built(apple);
    const run = apple.run;
    apple.run = (cmd, show) => {
      if (cmd.includes("submit") && apple.sent.length === 1) apple.answered = false;
      return run(cmd, show);
    };
    expect(() => b.go()).toThrow("Apple has not answered yet");
    expect(b.saved().apple).toMatchObject({ accepted: expect.any(String), image: { submission: expect.any(String) } });
    expect(differences(b.saved(), b.dir)).toEqual([]);
    expect(wanted(b.saved()).join()).toContain("Apple has not accepted its disk image");
    apple.answered = true;
    const signed = apple.asked("codesign").filter((c) => c.includes("--sign")).length;
    b.go(undefined);
    expect(apple.sent).toHaveLength(2);
    expect(apple.asked("codesign").filter((c) => c.includes("--sign"))).toHaveLength(signed);
    expect(b.doubts()).toEqual([]);
  });
  test("whose ticket is late is waited for; one that never comes leaves files that the next run goes on with", () => {
    const apple = Object.assign(new FakeApple(), { late: 3 });
    const b = built(apple);
    b.go();
    expect(b.doubts()).toEqual([]);
    const never = Object.assign(new FakeApple(), { late: 100 });
    const c = built(never);
    expect(() => c.go()).toThrow("Apple's ticket could not be put into Thing.app");
    expect(c.saved().apple?.image).toBeUndefined();
    never.late = 0;
    c.go();
    expect(never.sent).toHaveLength(2);
    expect(c.doubts()).toEqual([]);
  });
  test("changed after it was signed is not taken for signed", () => {
    const apple = new FakeApple();
    const path = unpack(apple.run, join(built(apple).dir, app.zip), temp(), app);
    expect(faults(apple.run, app, path, TEAM)).toEqual([]);
    writeFileSync(join(path, "Contents/MacOS/thing"), "another");
    expect(faults(apple.run, app, path, TEAM).join()).toContain("not valid");
  });
});

test("the release takes an app only signed and notarised, whether or not the recipe names the team", () => {
  const m = { ...parse(readFileSync(join(import.meta.dir, "fixtures/mac-build.json"), "utf8")) };
  const yes = { submission: "x", accepted: "y" };
  const said = (apple: MacBuild["apple"], team?: string) => mismatches({ ...m, apple }, { ...m, files: m.files.map((f) => f.name), checks: [], team, image: true }).join();
  expect(said(undefined)).toContain("signed ad hoc, and this release's are signed by a Developer ID");
  expect(said({ team: TEAM })).toContain("Apple has not accepted its programs");
  expect(said({ team: TEAM, ...yes })).toContain("Apple has not accepted its disk image");
  expect(said({ team: TEAM, ...yes, image: yes })).toBe("");
  expect(said({ team: TEAM, ...yes, image: yes }, "ZZZZZ99999")).toContain("not ZZZZZ99999");
});

describe("a run that ends in the middle", () => {
  /** Ends the run at the `at`th of Apple's commands, before it or right after it, and gives the same command again. */
  function cut(at: number, after: boolean): { apple: FakeApple; b: ReturnType<typeof built>; cut: string } {
    const apple = new FakeApple();
    const b = built(apple);
    const run = apple.run;
    let [left, where] = [at, ""];
    apple.run = (cmd, show, to) => {
      const now = left-- === 0;
      if (now) where = cmd.slice(0, 3).join(" ");
      if (now && !after) throw new Error("ended");
      const r = run(cmd, show, to);
      if (now) throw new Error("ended");
      return r;
    };
    if (where === "") try { b.go(); } catch (e) { if ((e as Error).message !== "ended") throw e; }
    left = -1;
    return { apple, b, cut: where };
  }
  test("goes on from there: nothing is lost, and nothing sent twice", () => {
    for (const after of [false, true])
      for (let at = 0; ; at++) {
        const { apple, b, cut: where } = cut(at, after);
        if (!where) {
          expect(at).toBeGreaterThan(15);
          break;
        }
        expect([where, differences(b.saved(), b.dir)]).toEqual([where, []]);
        b.go();
        expect([where, after, apple.sent.length, b.doubts(), wanted(b.saved())]).toEqual([where, after, 2, [], []]);
      }
  }, 120_000);
  test("between the renames of files that belong together is finished by the next", () => {
    const dir = built(new FakeApple()).dir;
    const m = parse(readFileSync(join(dir, MANIFEST), "utf8"));
    const made = [app.zip, app.image].map((name) => ({ name, path: join(temp(), name) }));
    for (const { path } of made) writeFileSync(path, "stapled");
    // As it stands after the first rename.
    for (const { name } of made) writeFileSync(join(dir, `.${name}.new`), "stapled");
    const other = temp();
    for (const n of ["tool", app.zip, app.image, MANIFEST]) writeFileSync(join(other, n), readFileSync(join(dir, n)));
    replace(other, m, made);
    writeFileSync(join(dir, ".mac-build.next.json"), readFileSync(join(other, MANIFEST)));
    renameSync(join(dir, `.${app.zip}.new`), join(dir, app.zip));
    const want = { ...m, files: m.files.map((f) => f.name), checks: [] };
    expect(kept(dir, want)?.files).toEqual(parse(readFileSync(join(other, MANIFEST), "utf8")).files);
    expect(readdirSync(dir).filter((n) => n.startsWith("."))).toEqual([]);
  });
  test("with half a manifest has no earlier files, and says so", () => {
    const { dir } = built(new FakeApple());
    const m = parse(readFileSync(join(dir, MANIFEST), "utf8"));
    writeFileSync(join(dir, MANIFEST), readFileSync(join(dir, MANIFEST), "utf8").slice(0, 100));
    quiet.mockClear();
    expect(kept(dir, { ...m, files: m.files.map((f) => f.name), checks: [] })).toBeUndefined();
    expect(quiet.mock.calls.join()).toContain("cannot be used, so they are built again: mac-build.json is not JSON");
  });
  test("whose receipt is not whole is not taken for sent, nor is one Apple refused", () => {
    const apple = Object.assign(new FakeApple(), { verdict: "Invalid" });
    const b = built(apple);
    expect(() => b.go()).toThrow("Apple refused the programs");
    expect(readdirSync(b.dir).filter((n) => n.startsWith(".sent"))).toEqual([]);
    apple.verdict = "Accepted";
    writeFileSync(receipt(b.dir, b.saved(), b.saved().files.map((f) => f.name)), '{"id": "00000000-0000-4000-8000-000000000009"');
    b.go();
    expect(apple.sent).toHaveLength(3);
  });
});

describe("a disk image that is in use", () => {
  test("is asked again, then unmounted by force, and what was found in it stands", () => {
    for (const [busy, forced] of [[2, 0], [4, 1]]) {
      const apple = new FakeApple();
      const b = built(apple);
      apple.busy = busy;
      expect(imageHolds(apple.run, b.dir, app, none)).toEqual([]);
      const asked = apple.asked("hdiutil").filter((c) => c[0] === "detach");
      expect([asked.length, asked.filter((c) => c.includes("-force")).length]).toEqual([busy + 1, forced]);
    }
  });
  test("does not hide why the check failed", () => {
    const apple = Object.assign(new FakeApple(), { busy: 99 });
    const b = built(apple);
    writeFileSync(join(b.dir, app.zip), "no zip");
    expect(() => imageHolds(apple.run, b.dir, app, none)).toThrow("tar");
  });
  test.if(process.platform === "darwin")("by a real program is unmounted all the same", () => {
    const dir = temp();
    const made = join(temp(), app.name);
    mkdirSync(join(made, "Contents"), { recursive: true });
    writeFileSync(join(made, "Contents/x"), "x");
    pack(asOwner, made, join(dir, app.zip));
    image(asOwner, made, app, join(dir, app.image));
    let [there, holder] = ["", undefined as ReturnType<typeof Bun.spawn> | undefined];
    const run: Run = (cmd, show, to) => {
      const r = asOwner(cmd, show, to);
      if (cmd[1] === "attach") {
        there = cmd[cmd.indexOf("-mountpoint") + 1];
        holder = Bun.spawn(["/usr/bin/tail", "-f", join(there, app.name, "Contents/x")], { stdout: "ignore", stderr: "ignore" });
        Bun.sleepSync(500);
      }
      return r;
    };
    expect(imageHolds(run, dir, app, none)).toEqual([]);
    holder?.kill();
    expect(asOwner(["mount"]).out).not.toContain(there);
    expect(existsSync(there)).toBe(false);
  }, 60_000);
});

describe("a Ctrl-C", () => {
  /** Runs fixtures/stopped.ts in a process group of its own, as a terminal does, and presses the key when it says so. */
  async function press(what: string) {
    const tmp = temp();
    const p = Bun.spawn(["bun", join(import.meta.dir, "fixtures/stopped.ts"), what], { env: { ...process.env, TMPDIR: tmp }, stdout: "pipe", stderr: "pipe", detached: true });
    const reader = p.stdout.getReader();
    for (let said = ""; !said.includes("now"); ) {
      const { value, done } = await reader.read();
      if (done) throw new Error(`it ended early: ${await new Response(p.stderr).text()}`);
      said += new TextDecoder().decode(value);
    }
    process.kill(-p.pid, "SIGINT");
    return { code: await p.exited, left: readdirSync(tmp).filter((n) => !n.startsWith("relmac.")), mounted: process.platform === "darwin" ? asOwner(["mount"]).out.includes(tmp) : false };
  }
  test("while Apple is asked leaves no folder behind", async () => {
    expect(await press("apple")).toEqual({ code: 130, left: [], mounted: false });
  }, 60_000);
  test.if(process.platform === "darwin")("while an image is looked into leaves none mounted", async () => {
    expect(await press("image")).toEqual({ code: 130, left: [], mounted: false });
  }, 60_000);
});

describe("right before the upload", () => {
  test("an app or an image without its ticket is refused", () => {
    const apple = new FakeApple();
    const said = built(apple).doubts().join("\n");
    expect(said).toContain("Thing.app has no ticket");
    expect(said).toContain("Thing-1.2.3.dmg has no ticket");
  });
  test("so is an image that holds another app than the zip, or something more", () => {
    const apple = new FakeApple();
    const b = built(apple);
    const other = unpack(apple.run, join(b.dir, app.zip), temp(), app);
    writeFileSync(join(other, "Contents/more"), "x");
    image(apple.run, other, app, join(b.dir, app.image));
    expect(imageHolds(apple.run, b.dir, app).join()).toContain("is not the one in Thing.app.zip: Contents/more");
  });
});

// The stand-ins are tars. Ad hoc, the real ditto, hdiutil and codesign can be asked.
test.if(process.platform === "darwin")("this Mac's own tools make an image that holds the zip's app", () => {
  const [dir, made] = [temp(), join(temp(), app.name)];
  mkdirSync(join(made, "Contents/MacOS"), { recursive: true });
  writeFileSync(join(made, "Contents/MacOS/thing"), readFileSync("/usr/bin/true"), { mode: 0o755 });
  writeFileSync(join(made, "Contents/Info.plist"), `<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>thing</string><key>CFBundleIdentifier</key><string>${app.identifier}</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>`);
  const s = signer(asOwner);
  s.sign(made, app.identifier);
  pack(asOwner, made, join(dir, app.zip));
  image(asOwner, made, app, join(dir, app.image));
  s.signImage(join(dir, app.image), app.imageIdentifier);
  expect(imageHolds(asOwner, dir, app)).toEqual([]);
  expect(faults(asOwner, app, unpack(asOwner, join(dir, app.zip), temp(), app))).toEqual([]);
  expect(faults(asOwner, { name: "the image", identifier: app.imageIdentifier }, join(dir, app.image))).toEqual([]);
  expect(faults(asOwner, app, made, TEAM).join("\n")).toContain("its team is not set");
}, 60_000);
