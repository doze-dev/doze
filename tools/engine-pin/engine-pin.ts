// Points doze at an engine release: writes packaging/containers-engine.pin from that release's own SHA256SUMS.
//
//   bun tools/engine-pin/engine-pin.ts 0.2.0
//
// The pin is `engine <version>` followed by the release's SHA256SUMS lines as published, unchanged. doze-cli compiles
// it in (`doze containers install` fetches that release on Linux, checked against these sums), and the app's bundle
// and the macOS CLI tarball carry that release's engine (`cargo xtask app-bundle --engine-pin`). Change it in a pull
// request of its own, after the engine release is published.
const version = process.argv[2];
if (!version || !/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error("usage: bun tools/engine-pin/engine-pin.ts X.Y.Z   (a published engine/vX.Y.Z of doze-dev/doze-containers)");
  process.exit(2);
}
const base = process.env.DOZE_ENGINE_RELEASES ?? "https://github.com/doze-dev/doze-containers/releases/download";
const url = `${base}/engine/v${version}/SHA256SUMS`;
const res = await fetch(url);
if (!res.ok) {
  console.error(`engine-pin: ${url} answered ${res.status}: is engine/v${version} published?`);
  process.exit(1);
}
const sums = (await res.text()).trim();
const lines = sums.split("\n");
const bad = lines.filter((l) => !/^[0-9a-f]{64} [ *]\S+$/.test(l));
if (bad.length > 0) {
  console.error(`engine-pin: ${url} has lines that are not sha256sum's:\n${bad.join("\n")}`);
  process.exit(1);
}
const darwin = `doze-containers-${version}-darwin-arm64.tar.gz`;
if (!lines.some((l) => l.endsWith(` ${darwin}`) || l.endsWith(`*${darwin}`))) {
  console.error(`engine-pin: ${url} does not list ${darwin}, which Doze.app bundles`);
  process.exit(1);
}
const path = new URL("../../packaging/containers-engine.pin", import.meta.url).pathname;
await Bun.write(path, `engine ${version}\n${sums}\n`);
console.log(`pinned engine ${version} (${lines.length} files) in packaging/containers-engine.pin`);
