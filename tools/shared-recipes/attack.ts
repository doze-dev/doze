// UNFINISHED, and paused while it is decided whether doze has code for each database at all. The cases for Valkey and those in
// postgres-{comings,goings,cuts,users}.ts were written for faults that the recipes here still have, and no whole run of
// them has ended yet. The cases in postgres.ts are the old script's, which held on 16 and 18 at commit 978210eed.
//
// Whether one project can reach another's part of a container that projects share: the recipes' own texts
// (crates/doze-config/recipes) on real servers, and every client coming in through the published port.
//
//   bun tools/shared-recipes/attack.ts <engine set> [--no-users] [image:version …]
//
// With `--no-users` a project's role in Postgres may not create users (no CREATEROLE), whatever the recipe says.
// `<engine set>` is a folder with doze-containerd and what it needs, such as doze-containers makes under
// target/containers-assets. The engine it starts is a throwaway one, in a temporary folder, and is gone afterwards; it
// pulls the images. Needs the `docker` command. Run it after every change to a recipe, and for every new version of an
// image. `RECIPES=<folder>` takes the recipes from there.
import { Engine, failures, Recipe } from "./engine";
import { postgres } from "./postgres";
import { valkey } from "./valkey";

const ALL = [
  ...["16", "17", "18"].map((v) => `postgres:${v}`),
  ...["7.2", "8.0", "8.1", "9.0", "9.1"].map((v) => `valkey/valkey:${v}`),
];
const [set, ...rest] = process.argv.slice(2);
if (!set) throw new Error("usage: bun attack.ts <engine set> [--no-users] [image:version …]");
const asked = rest.filter((a) => a !== "--no-users");
const own = await Recipe.read("postgres.hcl");
const noUsers = new Recipe(own.text.replaceAll(" LOGIN CREATEROLE", " LOGIN NOCREATEROLE"));
const forPostgres = rest.includes("--no-users") ? noUsers : own;
const forValkey = await Recipe.read("valkey.hcl");

const engine = new Engine(set);
let broken = false;
try {
  await engine.up();
  for (const image of asked.length ? asked : ALL) {
    console.log(image);
    if (image.startsWith("postgres:")) await postgres(engine, image, forPostgres);
    else await valkey(engine, image, forValkey);
  }
} catch (e) {
  broken = true;
  console.log(e);
} finally {
  await engine.end();
}
console.log(broken ? "the script broke" : failures() ? `${failures()} did not hold` : "every one held");
process.exit(broken || failures() ? 1 : 0);
