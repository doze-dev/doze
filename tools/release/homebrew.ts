// The Homebrew files of a release, from the templates in packaging/homebrew and the release's checksums.txt:
//
//   bun tools/release/homebrew.ts --version V --checksums FILE --out DIR [--without-mac]
//   bun tools/release/homebrew.ts --version V --from DIR --tap DIR      puts them into a checkout of the tap
//
// Homebrew has no prereleases, so a tap offers betas under a name of their own. Each name has a formula (the command) and a
// cask (the app):
//   doze        final releases only
//   doze-beta   every release: the betas, and the final one after them, so `brew upgrade doze-beta` never leaves a
//               person behind
// So a beta writes the files of doze-beta, and a final release those of both. A name never goes back in the tap: 0.4.2 leaves
// doze-beta alone while that has 0.5.0-beta.1. `--without-mac` is for a dry run, which has no files
// from the Mac: their checksums are zeros then, and such files are never sent to the tap.
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { version } from "./version";

const templates = resolve(import.meta.dir, "../../packaging/homebrew");
const NAMES = { doze: "Doze", "doze-beta": "DozeBeta" } as const;
type Name = keyof typeof NAMES;

/** The sha256 of each file in checksums.txt, as sha256sum writes it. */
export function sums(text: string): Map<string, string> {
  return new Map(text.split("\n").flatMap((l) => {
    const m = /^([0-9a-f]{64}) [ *](\S+)$/.exec(l);
    return m ? [[m[2], m[1]] as [string, string]] : [];
  }));
}

/** Each file for the tap by its path there. */
export function files(v: string, checksums: string, withoutMac = false): Map<string, string> {
  const parsed = version(v);
  if (!parsed) throw new Error(`'${v}' is not a version of doze`);
  const known = sums(checksums);
  const sum = (file: string, mac = false) => {
    const is = known.get(file) ?? (mac && withoutMac ? "0".repeat(64) : undefined);
    if (!is) throw new Error(`checksums.txt has no ${file}`);
    return is;
  };
  const values = {
    VERSION: v,
    SHA_DARWIN_ARM64: sum(`doze_${v}_darwin_arm64.tar.gz`, true),
    SHA_LINUX_AMD64: sum(`doze_${v}_linux_amd64.tar.gz`),
    SHA_LINUX_ARM64: sum(`doze_${v}_linux_arm64.tar.gz`),
    SHA_DMG: sum(`Doze-${v}.dmg`, true),
  };
  const fill = (template: string, name: Name) => {
    const all: Record<string, string> = { ...values, NAME: name, CLASS: NAMES[name], OTHER: name === "doze" ? "doze-beta" : "doze" };
    return readFileSync(join(templates, template), "utf8").replace(/__([A-Z][A-Z0-9_]*[A-Z0-9])__/g, (whole, key: string) => {
      if (all[key] === undefined) throw new Error(`${template} asks for ${whole}, which nothing fills in`);
      return all[key];
    });
  };
  const names: Name[] = parsed.beta ? ["doze-beta"] : ["doze", "doze-beta"];
  return new Map(names.flatMap((n) => [
    [`Formula/${n}.rb`, fill("doze.rb.tmpl", n)] as [string, string],
    [`Casks/${n}.rb`, fill("doze-cask.rb.tmpl", n)] as [string, string],
  ]));
}

/** Whether `v` may take the place of `there`, what the tap has under that name. */
export function goesUp(v: string, there: string | undefined): boolean {
  const has = /^ *version "([^"]+)"$/m.exec(there ?? "")?.[1];
  return !has || Bun.semver.order(v, has) >= 0;
}

/** Copies the files from `from` into the tap; a line on each. */
export function place(v: string, from: string, tap: string): string[] {
  return ["Formula", "Casks"].flatMap((kind) =>
    readdirSync(join(from, kind)).sort().map((name) => {
      const at = join(tap, kind, name);
      if (!goesUp(v, existsSync(at) ? readFileSync(at, "utf8") : undefined)) return `${kind}/${name} stays: the tap has a newer version than ${v}`;
      mkdirSync(join(tap, kind), { recursive: true });
      writeFileSync(at, readFileSync(join(from, kind, name)));
      return `${kind}/${name} is ${v}`;
    }),
  );
}

if (import.meta.main) {
  try {
    const flag = (name: string) => {
      const value = process.argv[process.argv.indexOf(`--${name}`) + 1];
      if (!process.argv.includes(`--${name}`) || !value) throw new Error(`--${name} needs a value`);
      return value;
    };
    if (process.argv.includes("--tap")) {
      console.log(place(flag("version"), flag("from"), flag("tap")).join("\n"));
      process.exit(0);
    }
    const out = flag("out");
    for (const [path, text] of files(flag("version"), readFileSync(flag("checksums"), "utf8"), process.argv.includes("--without-mac"))) {
      mkdirSync(join(out, path, ".."), { recursive: true });
      writeFileSync(join(out, path), text);
      console.log(path);
    }
  } catch (e) {
    console.error(`::error::${(e as Error).message}`);
    process.exit(1);
  }
}
