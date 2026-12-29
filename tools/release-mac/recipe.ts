// doze's macOS files: the command's tarball, with the pinned containers engine, and Doze.app in a zip and a disk image, with
// the same command and the same engine inside. release.yml takes them from the tag's draft and builds none of them.
import { copyFileSync, cpSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { version } from "../release/version";
import { type App, type Build, fromTarball, fromZip, type Recipe } from "./rules";

const tarball = (v: string) => `doze_${v}_darwin_arm64.tar.gz`;
const CLI = "dev.doze.cli";
const app = (v: string): App => ({ name: "Doze.app", zip: "Doze.app.zip", image: `Doze-${v}.dmg`, volume: "doze", identifier: "dev.doze.app", imageIdentifier: "dev.doze.app.image" });
const PIN = "packaging/containers-engine.pin";

const SAYS = "both programs run, and say their version";
const ENGINE = "the pinned engine is of one signer, whom the app's signature allows";
const WHOLE = "the tarball unpacks to doze, the licences and the pinned engine, and that doze runs";
const APP = "Doze.app has the same doze and engine, its programs run, and its engine answers (no VM)";

export const recipe: Recipe = {
  repository: "doze-dev/doze",
  workflow: "release.yml",
  version: (tag) => (tag.startsWith("v") ? version(tag.slice(1))?.full : undefined),
  tag: (v) => `v${v}`,
  treeVersion: () => "0.0.0", // the version is the tag's alone
  files: (v) => [tarball(v), app(v).zip, app(v).image],
  checks: [ENGINE, SAYS, WHOLE, APP],
  programs: (dir, v) => [
    { name: "doze", bytes: fromTarball(join(dir, tarball(v)), "doze"), newestMacos: "11.0", identifier: CLI },
    { name: "doze-app", bytes: fromZip(join(dir, app(v).zip), `${app(v).name}/Contents/MacOS/doze-app`), newestMacos: "14.0", identifier: app(v).identifier, inApp: true },
  ],
  app,
  env: { RUSTFLAGS: "-D warnings", CARGO_INCREMENTAL: "0" },
  targets: [],

  async build(b) {
    metal(b);
    // Fetched from doze-containers' engine/vX.Y.Z and checked against the pin; the task fails when the pin names no macOS engine.
    const engine = b.read(["cargo", "xtask", "engine-pin"]).split("\n").at(-1) as string;
    // Before the long builds: an engine that the app cannot carry stops the release.
    await b.check(ENGINE, () => signerOf(b, engine));
    const version = { DOZE_VERSION: b.version, DOZE_COMMIT: b.commit };
    await b.run(["cargo", "build", "--locked", "--profile", "release-doze", "-p", "doze-cli"], version);
    await b.run(["cargo", "build", "--locked", "--profile", "release-app", "-p", "doze-app"], version);
    const doze = join(b.src, "target/release-doze/doze");
    b.sign(doze, CLI);
    await b.check(SAYS, () => [doze, join(b.src, "target/release-app/doze-app")].forEach((p) => says(b, p)));
    await command(b, doze, engine);
    await bundle(b, doze);
  },
};

/** The app's shaders are compiled by it. Asked for in the build's own environment, before an hour is spent. */
function metal(b: Build) {
  try {
    b.read(["xcrun", "metal", "--version"]);
  } catch {
    throw new Error("there is no Metal toolchain (Xcode ships it apart): run `xcodebuild -downloadComponent MetalToolchain`");
  }
}

function says(b: Build, program: string) {
  const said = b.read([program, "version"]);
  console.log(said);
  if (!said.startsWith(`doze ${b.version} `)) throw new Error(`${program} version says '${said}', not ${b.version}`);
}

/** The engine is signed already, by its own release, and stays as it is: its manifest has the programs' checksums. An app
 * signed with a Developer ID may only hold an engine of the same one; an ad hoc app is for trying, and takes any. */
export function engineRefusal(teams: (string | undefined)[], team: string | undefined, pinned: string): string | undefined {
  const whose = (t: string | undefined) => (t ? `by team ${t}` : "ad hoc");
  if (new Set(teams).size !== 1) return `the programs of engine ${pinned} are not signed by one signer (${teams.map(whose).join(", ")})`;
  if (!team || teams[0] === team) return undefined;
  return `engine ${pinned}, which ${PIN} names, is signed ${whose(teams[0])}, and this release by team ${team}: Apple would refuse the app. Move the pin to an engine that team signed, in a pull request (bun tools/engine-pin/engine-pin.ts X.Y.Z), and release from there`;
}

const pinned = (b: Build) => /^engine (\S+)/.exec(readFileSync(join(b.src, PIN), "utf8"))?.[1] ?? "?";

function signerOf(b: Build, engine: string) {
  const teams = ["doze-containerd", "doze-vmm"].map((name) => {
    const r = Bun.spawnSync(["codesign", "--display", "--verbose=2", join(engine, name)], { env: b.env, stdout: "pipe", stderr: "pipe" });
    if (r.exitCode !== 0) throw new Error(`${name} of the engine is not signed: ${r.stderr.toString().trim()}`);
    return /^TeamIdentifier=([A-Z0-9]{10})$/m.exec(r.stderr.toString())?.[1];
  });
  const why = engineRefusal(teams, b.team, pinned(b));
  if (why) throw new Error(why);
  console.log(`engine ${pinned(b)}, signed ${teams[0] ? `by team ${teams[0]}` : "ad hoc"}`);
}

/** The engine in `dir` is the one the pin names. */
function isPinned(b: Build, dir: string) {
  const has = (JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8")) as { engine?: string }).engine;
  if (has !== pinned(b)) throw new Error(`the engine in ${dir} is ${has}, and the pin names ${pinned(b)}`);
}

async function command(b: Build, doze: string, engine: string) {
  const tar = b.dir("tar");
  mkdirSync(join(tar, "libexec"));
  copyFileSync(doze, join(tar, "doze"));
  for (const f of ["LICENSE", "NOTICE"]) copyFileSync(join(b.src, f), join(tar, f));
  cpSync(engine, join(tar, "libexec/doze-containers"), { recursive: true });
  const made = join(b.out, tarball(b.version));
  await b.run(["tar", "-C", tar, "-czf", made, "doze", "LICENSE", "NOTICE", "libexec"]);
  await b.check(WHOLE, async () => {
    const x = b.dir("unpacked");
    await b.run(["tar", "-xzf", made, "-C", x]);
    says(b, join(x, "doze"));
    isPinned(b, join(x, "libexec/doze-containers"));
  });
}

async function bundle(b: Build, doze: string) {
  const { name, identifier } = app(b.version);
  // xtask signs it ad hoc: the build is told no identity. The command inside is then the tarball's, byte for byte.
  await b.run(["cargo", "xtask", "app-bundle", "--no-build", "--id", identifier, "--version", b.version, "--cli", doze, "--engine-pin", "--out", b.dir("app")]);
  const path = join(b.dir("app"), name);
  const inside = join(path, "Contents/MacOS/doze");
  copyFileSync(doze, inside);
  b.sign(path, identifier);
  await b.check(APP, async () => {
    if (!readFileSync(inside).equals(readFileSync(doze))) throw new Error("the doze in Doze.app is not the tarball's");
    for (const p of ["doze", "doze-app"]) says(b, join(path, "Contents/MacOS", p));
    isPinned(b, join(path, "Contents/Resources/containers"));
    await b.run(["sh", "packaging/darwin/engine-smoke.sh", path]);
  });
  b.pack(path, app(b.version));
}
