// A port of 127.0.0.1 held by the shared-containers proof: whoever calls there is hung up on.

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
