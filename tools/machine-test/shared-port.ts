// The ports of 127.0.0.1 the shared-containers proofs use: free ones, and one that is held, where whoever calls is hung up on.

import { createServer } from "node:net";
import { sleep } from "./sys";

/** `called`: how often it was, so far. */
export type Listening = { called: () => number; close: () => Promise<void> };

/** Holds `port`, tried for `seconds`; `null` when somebody else has it. */
export async function listen(port: number, seconds = 0): Promise<Listening | null> {
  const until = performance.now() + seconds * 1000;
  for (;;) {
    let called = 0;
    const server = createServer((c) => {
      called += 1;
      c.destroy();
    });
    const ours = await new Promise<boolean>((ok) => {
      server.once("error", () => ok(false));
      server.listen(port, "127.0.0.1", () => ok(true));
    });
    if (ours) return { called: () => called, close: () => new Promise((done) => server.close(() => done())) };
    if (performance.now() >= until) return null;
    await sleep(20);
  }
}

/** `count` free ports, each still free with 1000 and with 2000 added (a project's own container and its second app have
 * those). None is one that a doze gives its services (20,000 to 32,000, `doze-engine/src/ports.rs`) or that macOS hands out
 * (from 49,152): somebody else here may be about to use it. */
export async function freePorts(count: number): Promise<number[]> {
  const free = (port: number) =>
    new Promise<boolean>((ok) => {
      const s = createServer();
      s.once("error", () => ok(false));
      s.listen(port, "127.0.0.1", () => s.close(() => ok(true)));
    });
  const found: number[] = [];
  while (found.length < count) {
    const port = 33_000 + Math.floor(Math.random() * 12_000);
    const near = found.some((p) => [0, 1000, 2000].includes(Math.abs(p - port)));
    if (!near && (await free(port)) && (await free(port + 1000)) && (await free(port + 2000))) found.push(port);
  }
  return found;
}
