// An app from its signed build to a release's two files with Apple's ticket in them, and every place it can stop on the way.
import { afterAll, describe, expect, spyOn, test } from "bun:test";
import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { doubts, faults, notarise, signer } from "./apple";
import { image, imageHolds, pack, unpack } from "./bundle";
import { FakeApple, SHA1, TEAM, temp } from "./fake";
import { differences, entry, MANIFEST, type MacBuild, mismatches, parse, write } from "./manifest";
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
test.if(process.platform === "darwin")("this Mac's own tools make an image that holds the zip's app", async () => {
  const { asOwner } = await import("./apple");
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
