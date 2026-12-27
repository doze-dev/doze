// Refreshes the console snapshots of the modules that live in other repositories (kafka in doze-broker, aws in
// doze-cloud), which the `consoles` fixture reads: bun apps/doze-app/fixtures/snapshots/sync.ts [ref]
// Each module's own test pins its snapshot (console.snapshot.json); this copies the one at `ref` (default main), then
// regenerate the fixture: bun run apps/doze-app/fixtures/consoles.ts > apps/doze-app/fixtures/scripts/consoles.ndjson
const ref = process.argv[2] ?? "main";
const here = new URL("./", import.meta.url).pathname;
const from: Record<string, string> = {
  "kafka.console.json": `doze-dev/doze-broker/${ref}/crates/doze-broker/src/module/console.snapshot.json`,
  "aws.console.json": `doze-dev/doze-cloud/${ref}/crates/doze-cloud/src/module/console.snapshot.json`,
};
for (const [file, path] of Object.entries(from)) {
  const r = await fetch(`https://raw.githubusercontent.com/${path}`);
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  const text = await r.text();
  JSON.parse(text); // a snapshot, not an error page
  await Bun.write(here + file, text);
  console.log(`${file} ← ${path}`);
}
