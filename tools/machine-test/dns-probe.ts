// Asks a DNS server one question every ~10 ms, each with a 100 ms limit, until a stop file appears; then writes what it
// saw as one JSON line: the longest stretch with no answer, and how many questions went unanswered. For the
// netd-preferred machine check (netd-prefer-check.sh): dig cannot time out under a second.
//
//   bun tools/machine-test/dns-probe.ts <port> <stop-file> <out-file>

import { createSocket } from "node:dgram";
import { existsSync, writeFileSync } from "node:fs";

const [port, stopFile, outFile] = process.argv.slice(2);
if (!port || !stopFile || !outFile) {
  console.error("usage: dns-probe.ts <port> <stop-file> <out-file>");
  process.exit(2);
}

/** An A question for probe.doze, with id `id`. */
function question(id: number): Buffer {
  const head = Buffer.from([id >> 8, id & 0xff, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
  const name = Buffer.from([5, ...Buffer.from("probe"), 4, ...Buffer.from("doze"), 0, 0, 1, 0, 1]);
  return Buffer.concat([head, name]);
}

const sock = createSocket("udp4");
let waiting: ((ok: boolean) => void) | null = null;
let expect = -1;
sock.on("message", (m) => {
  if (m.length >= 2 && ((m[0] << 8) | m[1]) === expect && waiting) waiting(true);
});
sock.on("error", () => {});

function ask(id: number): Promise<boolean> {
  return new Promise((resolve) => {
    expect = id;
    const t = setTimeout(() => resolve(false), 100);
    waiting = (ok) => {
      clearTimeout(t);
      resolve(ok);
    };
    sock.send(question(id), Number(port), "127.0.0.1");
  });
}

const start = performance.now();
let last = start;
let longest = 0;
let missed = 0;
let asked = 0;
for (let id = 1; !existsSync(stopFile); id = (id % 65535) + 1) {
  asked++;
  if (await ask(id)) {
    const now = performance.now();
    longest = Math.max(longest, now - last);
    last = now;
  } else {
    missed++;
  }
  await Bun.sleep(10);
}
longest = Math.max(longest, performance.now() - last);
writeFileSync(outFile, `${JSON.stringify({ longest_ms: Math.round(longest), missed, asked })}\n`);
sock.close();
