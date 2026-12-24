// A port of 127.0.0.1 held by the shared-containers proof: whoever calls there is hung up on.

import { createServer } from "node:net";
import { sleep } from "./sys";

/** `close`: how often it was called. */
export type Listening = { close: () => Promise<number> };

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
    if (ours) return { close: () => new Promise((done) => server.close(() => done(called))) };
    if (performance.now() >= until) return null;
    await sleep(20);
  }
}
