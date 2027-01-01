// What the planner assumes, checked against the code (check.sh runs this on every change):
//
//   1. Every `src/**/tests.rs` and `src/**/tests/` module is compiled only under `#[cfg(test)]`, so a change there can
//      reach no other crate (decide.ts's testOnly).
//   2. Every path a crate reads outside its own folder (an include_str!/include_bytes!, or a test that opens a file
//      through CARGO_MANIFEST_DIR) is tied back to that crate: by rules.ts's EXTRA, by being in a crate it depends on
//      (and not in that crate's tests or testdata, which the planner treats as private), or by EVERYTHING.
//   3. Core and what left for its own repository (kafka, aws, the containers engine) meet only through the SDK: no core
//      crate depends on one of their crates, and their crates depend only on their own group and the SDK list.
//
//   bun tools/ci-plan/guard.ts        exit 1 with every problem listed
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize, relative, resolve } from "node:path";
import { cfgIsTest, testOnly } from "./decide";
import { closure, parseLock, workspace } from "./graph";
import { memberDirs } from "./plan";
import { EVERYTHING, EXTRA } from "./rules";

const root = resolve(import.meta.dir, "../..");
const problems: string[] = [];

function rsFiles(dir: string, out: string[] = []): string[] {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.name === "target" || e.name === "fuzz" || e.name === "node_modules") continue;
    const p = join(dir, e.name);
    if (e.isDirectory()) rsFiles(p, out);
    else if (e.name.endsWith(".rs")) out.push(p);
  }
  return out;
}

const ws = workspace(parseLock(readFileSync(join(root, "Cargo.lock"), "utf8")), memberDirs("HEAD"));

// 1. tests modules are #[cfg(test)]: every src/**/tests.rs, and every src/**/tests/ folder (its mod.rs, or the module that
// names it), the two shapes decide.ts's testOnly treats as private to the crate.
const testsDirs = (dir: string, out: string[] = []): string[] => {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (!e.isDirectory()) continue;
    const p = join(dir, e.name);
    if (e.name === "tests") out.push(p);
    testsDirs(p, out);
  }
  return out;
};
for (const [, dir] of ws.dirs) {
  const src = join(root, dir, "src");
  if (!existsSync(src)) continue;
  const modules = [...rsFiles(src).filter((f) => /(^|\/)tests\.rs$/.test(relative(src, f))), ...testsDirs(src).map((d) => join(d, "mod.rs"))];
  for (const f of modules) {
    const parentDir = dirname(f.endsWith("/mod.rs") ? dirname(f) : f);
    const parent = [`${parentDir}.rs`, join(parentDir, "mod.rs"), join(parentDir, "lib.rs"), join(parentDir, "main.rs")].find(existsSync);
    if (!parent) {
      problems.push(`${relative(root, f)}: no parent module found`);
      continue;
    }
    const text = readFileSync(parent, "utf8");
    const m = text.match(/((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([a-z]+\))?\s+)?mod tests\s*;/);
    if (m && !cfgIsTest(m[1])) problems.push(`${relative(root, f)}: \`mod tests;\` in ${relative(root, parent)} is not under #[cfg(test)]`);
  }
}

// 2. reads outside a crate's folder
const memberOf = (path: string) => {
  let best: string | undefined;
  for (const [n, d] of ws.dirs) if ((path === d || path.startsWith(`${d}/`)) && (!best || d.length > (ws.dirs.get(best) as string).length)) best = n;
  return best;
};
const covered = (reader: string, path: string): string | undefined => {
  if (EVERYTHING.some((r) => r.test(path))) return "EVERYTHING";
  for (const e of EXTRA) if (e.path.test(path) && e.members.includes(reader)) return `EXTRA (${e.why})`;
  const owner = memberOf(path);
  if (owner && owner !== reader && closure(ws, reader).has(owner) && !testOnly(ws.dirs.get(owner) as string, path)) return `a dependency (${owner})`;
  return undefined;
};
// `"../x"`, and the spellings joined to CARGO_MANIFEST_DIR: `"/../x"` (concat!) and `"{}/../x"` (format!), which the
// first spelling alone misses.
const literal = /"(?:\{\})?\/?((?:\.\.\/)+[^"]*|\.\.)"/g;
for (const [name, dir] of ws.dirs) {
  const crateDir = join(root, dir);
  for (const f of rsFiles(crateDir)) {
    const lines = readFileSync(f, "utf8").split("\n");
    lines.forEach((line, i) => {
      if (/^\s*(\/\/|\*)/.test(line)) return;
      for (const m of line.matchAll(literal)) {
        // A placeholder (`{name}`) and what follows it is filled in at run time: the folder before it is what is read.
        const lit = m[1].replace(/\/?\{[^}]*\}.*$/, "");
        // include_str!/include_bytes! resolve from the file; everything else is taken to be joined to CARGO_MANIFEST_DIR.
        const base = /include_(str|bytes)!\(\s*"$/.test(line.slice(0, m.index + 1)) ? dirname(f) : crateDir;
        const target = normalize(join(base, lit));
        const rel = relative(root, target);
        if (rel.startsWith("..")) continue; // outside the repository (a sibling checkout such as ../doze): not CI's
        if (rel === dir || rel.startsWith(`${dir}/`)) continue; // its own folder
        // A folder above the crate (the root, crates/): the path is completed by later literals; check those.
        const isAncestor = rel === "" || `${dir}/`.startsWith(`${rel}/`);
        const paths = isAncestor
          ? [...lines.slice(i, i + 12).join("\n").matchAll(/"([a-z0-9_][a-zA-Z0-9_./{}-]*\/[a-zA-Z0-9_./{}-]*)"/g)].map((x) => normalize(join(rel, x[1].replace(/\{[^}]*\}/g, "x"))))
          : [rel];
        for (const p of paths) {
          if (!p || p.startsWith("..") || p === dir || p.startsWith(`${dir}/`)) continue;
          // A folder that holds the crate (the root, crates/) is where a path starts, not what is read: test inputs
          // such as "a/../.." (doze-oci's and doze-runspec's path-cleaning cases) normalise to one.
          if (p === "." || `${dir}/`.startsWith(`${p}/`)) continue;
          const pExists = existsSync(join(root, p)) && (statSync(join(root, p)).isFile() || statSync(join(root, p)).isDirectory());
          if (!pExists) continue;
          if (!covered(name, p) && !covered(name, `${p}/x`)) problems.push(`${relative(root, f)}:${i + 1}: ${name} reads ${p}, which no rule ties to it (rules.ts EXTRA)`);
        }
      }
    });
  }
}

// A test that starts a doze program says that it is under a test, and gives it a home: one that did not closed the
// person's own ~/.doze (2026-12-26). doze-cli's tests all take the program from one file, which does.
const OWN_START = "crates/doze-cli/tests/support/program.rs";
// Run as root on purpose, with a user and a home made for them; they do nothing in an ordinary run.
const AS_ROOT = new Set(["crates/doze-names/tests/setup_root.rs", "crates/doze-names/tests/under_sudo.rs"]);
function startsUnsaid(path: string, text: string): string | undefined {
  if (!/CARGO_BIN_EXE_(doze|doze-app|doze-names)"/.test(text) || AS_ROOT.has(path)) return;
  if (path.startsWith("crates/doze-cli/tests/") && path !== OWN_START) return `${path} names the built doze itself: start it through support/program.rs, which gives it a home of its own`;
  if (!/DOZE_UNDER_TEST|guard::UNDER_TEST/.test(text)) return `${path} starts a doze program without DOZE_UNDER_TEST=1: it could reach the person's own ~/.doze`;
}
for (const f of new Bun.Glob("{crates,apps}/*/{src,tests}/**/*.rs").scanSync({ cwd: root })) {
  const problem = startsUnsaid(f, readFileSync(join(root, f), "utf8"));
  if (problem) problems.push(problem);
}

// 3. The repository boundary (the split, 2026-12): kafka, aws and the containers engine live in doze-broker, doze-cloud and
// doze-containers, and use core
// only through the SDK. No core crate may depend on a module's crates, and a module's crates may depend only on their own
// group and the SDK. (Reads across the boundary are check 2's: a module's folders are tied to no core crate.)
const GROUPS: Record<string, (n: string) => boolean> = {
  broker: (n) => n.startsWith("kafka-") || n === "doze-kafka",
  cloud: (n) => n.startsWith("aws-") || n === "doze-aws",
  // The containers engine (doze-containers repository): never linked by core, only spoken to over its protocol.
  containers: (n) => ["doze-containers", "doze-guest", "doze-dockerapi", "doze-ext4", "doze-containers-policy", "doze-compose", "doze-registry"].includes(n),
};
export const SDK = new Set([
  "doze-os", "doze-runtime", "doze-fs", "doze-fs-space", "doze-store", "doze-bolt", "doze-hostguard",
  "doze-module-proto", "doze-module-derive", "doze-module", "doze-module-host",
  "doze-engine", "doze-journal", "doze-logstore", "doze-module-test", "doze-names",
  // The containers protocol, for the CLI, the app, doze-cloud (ECS, Lambda images) and the engine itself.
  "doze-oci", "doze-containers-proto", "doze-containers-client", "doze-runspec",
  // What Doze Containers says, once, for every surface that says it: `dzc` (built in doze-containers), `doze containers`,
  // the terminal UI and the app. doze-display is the marks, state words and tones the view takes so a container reads
  // like a module; it has no dependencies of its own.
  "doze-containers-view", "doze-display",
  // The commands of Doze Containers as a library: `dzc` in doze-containers is a main of a few lines over it.
  "doze-containers-cli",
  // The live view (`top`) as a library, on ratatui and crossterm: the commands call it once, so `dzc` carries it too.
  "doze-containers-tui",
  // Opening a connection by racing a host's IPv6 and IPv4 addresses, and the one pin of ureq (`doze_dial::ureq`): for
  // doze-fetch here and the container engine's registry transport in doze-containers.
  "doze-dial",
  // Sorting a list and building a sorted map, compiled once: doze-hcl, doze-engine, the views and the commands use it.
  "doze-order",
  // The local socket as blocking I/O: doze-os and the containers' client, which the engine links without tokio.
  "doze-local",
  // Starting a program with none of this process's open files: doze-os, and what does without tokio.
  "doze-start",
  // The server side of the OCI Distribution API over doze-oci's store: the container engine's registry here, and
  // doze-cloud's ECR (and any later module that serves images) without linking the engine.
  "doze-oci-registry",
  // A volume's files out of the engine and back: `dzc volume cp`, and doze's backups here.
  "doze-volume-copy",
]);
const groupOf = (n: string) => Object.keys(GROUPS).find((g) => GROUPS[g](n));
for (const [n, ds] of ws.deps) {
  const g = groupOf(n);
  for (const d of ds) {
    const dg = groupOf(d);
    if (!g && dg) problems.push(`${n} (core) depends on ${d} (${dg}): core may not depend on a module's crates`);
    else if (g && dg !== g && !SDK.has(d)) problems.push(`${n} (${g}) depends on ${d}, which is neither ${g}'s nor in the SDK (guard.ts SDK)`);
  }
}

if (problems.length) {
  console.error(`ci-plan guard: ${problems.length} problem${problems.length === 1 ? "" : "s"}\n  ${problems.join("\n  ")}`);
  process.exit(1);
}
console.log("ci-plan guard: every tests module is #[cfg(test)], every path read outside a crate is tied to it, and core and the modules meet only through the SDK");
