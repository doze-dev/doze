// doze's macOS files from the owner's Mac: the CLI's tarball (with the pinned containers engine) and the bare binary,
// by the commands release.yml's `cli` job ran on GitHub's macOS runner until 2026-12-24. Doze.app is not among them: its
// job, `app-macos`, still runs there, with Apple's signing, and puts this binary inside the app.
import { copyFileSync, cpSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fromTarball, type Recipe } from "./rules";

const tarball = (v: string) => `doze_${v}_darwin_arm64.tar.gz`;
const BINARY = "doze-darwin_arm64";
const SAYS = "it runs, and says its version";
const WHOLE = "the tarball unpacks to doze, the licences and the pinned engine, and that doze runs";

export const recipe: Recipe = {
  repository: "doze-dev/doze",
  workflow: "release.yml",
  version: (tag) => /^v(\d+\.\d+\.\d+)$/.exec(tag)?.[1],
  tag: (v) => `v${v}`,
  treeVersion: () => "0.0.0", // the version is the tag's alone
  files: (v) => [tarball(v), BINARY],
  checks: [SAYS, WHOLE],
  programs: (dir, v) => [
    { name: BINARY, bytes: readFileSync(join(dir, BINARY)), newestMacos: "11.0" },
    { name: "doze, in the tarball", bytes: fromTarball(join(dir, tarball(v)), "doze"), newestMacos: "11.0" },
  ],
  env: { RUSTFLAGS: "-D warnings", CARGO_INCREMENTAL: "0" },
  targets: [],

  async build(b) {
    const says = (program: string) => {
      const said = b.read([program, "version"]);
      console.log(said);
      if (!said.startsWith(`doze ${b.version} `)) throw new Error(`doze version says '${said}', not ${b.version}`);
    };
    await b.run(["cargo", "build", "--locked", "--profile", "release-doze", "-p", "doze-cli"], { DOZE_VERSION: b.version, DOZE_COMMIT: b.commit });
    const doze = join(b.src, "target/release-doze/doze");
    await b.check(SAYS, () => says(doze));
    // Fetched from doze-containers' engine/vX.Y.Z and checked against packaging/containers-engine.pin; the task fails when
    // the pin names no macOS engine.
    const engine = b.read(["cargo", "xtask", "engine-pin"]).split("\n").at(-1) as string;
    const tar = b.dir("tar");
    mkdirSync(join(tar, "libexec"));
    copyFileSync(doze, join(tar, "doze"));
    for (const f of ["LICENSE", "NOTICE"]) copyFileSync(join(b.src, f), join(tar, f));
    cpSync(engine, join(tar, "libexec/doze-containers"), { recursive: true });
    const made = join(b.out, tarball(b.version));
    await b.run(["tar", "-C", tar, "-czf", made, "doze", "LICENSE", "NOTICE", "libexec"]);
    copyFileSync(doze, join(b.out, BINARY));
    await b.check(WHOLE, async () => {
      const x = b.dir("unpacked");
      await b.run(["tar", "-xzf", made, "-C", x]);
      says(join(x, "doze"));
      const pinned = /^engine (\S+)/.exec(readFileSync(join(b.src, "packaging/containers-engine.pin"), "utf8"))?.[1];
      const manifest = JSON.parse(readFileSync(join(x, "libexec/doze-containers/manifest.json"), "utf8")) as { version?: string };
      if (!pinned || manifest.version !== pinned) throw new Error(`the tarball's engine is ${manifest.version}, and the pin names ${pinned}`);
    });
  },
};
