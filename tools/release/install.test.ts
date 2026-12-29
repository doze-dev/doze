// scripts/install.sh against a GitHub made of files: which version it takes, and that it installs that one.
import { describe, expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { sha256 } from "../release-mac/manifest";

// Each starts many programs, and the Mac may be busy.
setDefaultTimeout(60_000);

const script = resolve(import.meta.dir, "../../scripts/install.sh");
const program = (path: string, text: string) => {
  writeFileSync(path, `#!/bin/sh\n${text}`);
  chmodSync(path, 0o755);
};

/** Runs the installer where GitHub's list has `tags`, newest first, each doze's with its Linux tarball. */
function install(tags: string[], args: string[] = [], env: Record<string, string> = {}, spaced = true) {
  const dir = mkdtempSync(join(tmpdir(), "install."));
  const [bin, web, to] = ["bin", "web", "to"].map((d) => join(dir, d));
  for (const d of [bin, web]) mkdirSync(d);
  program(join(bin, "uname"), 'case $1 in -s) echo Linux ;; *) echo x86_64 ;; esac\n');
  // The address is the last argument; a file is served by the last part of its address.
  program(join(bin, "curl"), `out=; while [ $# -gt 1 ]; do case $1 in -o) out=$2; shift 2 ;; *) shift ;; esac; done
echo "$1" >> ${dir}/asked
case $1 in *per_page=100) f=${web}/list ;; *) f=${web}/$(basename "$(dirname "$1")")-$(basename "$1") ;; esac
[ -f "$f" ] || exit 22
if [ -n "$out" ]; then cp "$f" "$out"; else cat "$f"; fi\n`);
  writeFileSync(join(web, "list"), JSON.stringify(tags.map((t) => ({ url: "x", tag_name: t, prerelease: t.includes("-") })), null, spaced ? 2 : undefined));
  for (const tag of tags.filter((t) => /^v\d/.test(t))) {
    const v = tag.slice(1);
    const name = `doze_${v}_linux_amd64.tar.gz`;
    program(join(dir, "doze"), `echo "doze ${v} (linux/amd64)"\n`);
    Bun.spawnSync(["tar", "-C", dir, "-czf", join(web, `${tag}-${name}`), "doze"]);
    writeFileSync(join(web, `${tag}-checksums.txt`), `${sha256(readFileSync(join(web, `${tag}-${name}`)))}  ${name}\n`);
  }
  const r = Bun.spawnSync(["sh", script, "--dir", to, ...args], { env: { PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`, HOME: dir, TMPDIR: tmpdir(), ...env } });
  const said = r.stdout.toString();
  return { code: r.exitCode, said, err: r.stderr.toString(), has: existsSync(join(to, "doze")) ? /^doze (\S+) \(linux/m.exec(said)?.[1] : undefined };
}

describe("install.sh takes", () => {
  const modules = ["aws", "module/kafka/v0.2.6", "sdk-v0.22.0", "vNext"];
  test.each<[string, string[], string[], string]>([
    ["the final release above the betas", ["v0.5.0-beta.1", "v0.4.0", "v0.4.0-beta.2", ...modules], [], "0.4.0"],
    ["the highest, not the one made last", ["v0.3.9", "v0.10.0", "v0.4.0"], [], "0.10.0"],
    ["the newest beta while there is nothing else", [...modules, "v0.4.0-beta.9", "v0.4.0-beta.10", "v0.4.0-beta.2"], [], "0.4.0-beta.10"],
    ["a beta when asked", ["v0.4.0", "v0.5.0-beta.1"], ["--beta"], "0.5.0-beta.1"],
    ["the final release when asked for betas, once it is out", ["v0.4.0-beta.10", "v0.4.0"], ["--beta"], "0.4.0"],
    ["the version named", ["v0.5.0", "v0.4.0-beta.1"], ["--version", "v0.4.0-beta.1"], "0.4.0-beta.1"],
  ])("%s", (_, tags, args, version) => {
    const got = install(tags, args);
    expect([got.err, got.code, got.has]).toEqual(["", 0, version]);
    expect(got.said.includes("(a beta)")).toBe(version.includes("beta"));
    // The same list on one line.
    expect(install(tags, args, {}, false).has).toBe(version);
  });
  test("a beta by the variable, and nothing where there is no doze at all", () => {
    expect(install(["v0.4.0", "v0.5.0-beta.1"], [], { DOZE_BETA: "1" }).has).toBe("0.5.0-beta.1");
    const none = install(modules);
    expect([none.code, none.has]).toEqual([1, undefined]);
    expect(none.err).toContain("could not find the latest release");
  });
});
