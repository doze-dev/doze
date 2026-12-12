import { describe, expect, test } from "bun:test";
import { createSocket } from "node:dgram";
import { ask, CODE, payload, serve } from "./udp";

/** A UDP port on 127.0.0.1 that nothing listens on (bound, read and released). */
async function closedPort(): Promise<number> {
  const s = createSocket("udp4");
  const port = await new Promise<number>((ok) => s.bind(0, "127.0.0.1", () => ok(s.address().port)));
  await new Promise<void>((ok) => s.close(() => ok()));
  return port;
}

describe("the UDP probe", () => {
  test("a datagram to an echo server comes back whole", async () => {
    const e = await serve("127.0.0.1", 0);
    try {
      for (const size of [0, 1, 1400, 8000]) {
        const a = await ask("127.0.0.1", e.port, size, 2000);
        expect(a.outcome).toBe("echo");
      }
    } finally {
      await e.close();
    }
  });

  test("a closed port on loopback is refused at once, not silent", async () => {
    const a = await ask("127.0.0.1", await closedPort(), 32, 2000);
    expect(a.outcome).toBe("refused");
    expect(a.ms).toBeLessThan(1000);
  });

  test("a server that answers something else is wrong", async () => {
    const s = createSocket("udp4");
    s.on("message", (_m, from) => s.send(Buffer.from("not it"), from.port, from.address));
    const port = await new Promise<number>((ok) => s.bind(0, "127.0.0.1", () => ok(s.address().port)));
    try {
      expect((await ask("127.0.0.1", port, 32, 2000)).outcome).toBe("wrong");
    } finally {
      s.close();
    }
  });

  test("a server that keeps quiet is silent after the wait", async () => {
    const s = createSocket("udp4");
    const port = await new Promise<number>((ok) => s.bind(0, "127.0.0.1", () => ok(s.address().port)));
    try {
      const a = await ask("127.0.0.1", port, 32, 300);
      expect(a.outcome).toBe("silent");
      expect(a.ms).toBeGreaterThanOrEqual(290);
    } finally {
      s.close();
    }
  });

  test("the echo server also echoes TCP on the same port", async () => {
    const e = await serve("127.0.0.1", 0);
    try {
      const got = await new Promise<string>((ok, no) => {
        let text = "";
        Bun.connect({
          hostname: "127.0.0.1",
          port: e.port,
          socket: {
            open: (s) => void s.write("hello"),
            data: (s, d) => {
              text += d.toString();
              if (text.length >= 5) {
                s.end();
                ok(text);
              }
            },
            error: (_s, err) => no(err),
          },
        });
      });
      expect(got).toBe("hello");
    } finally {
      await e.close();
    }
  });

  test("outcomes keep their exit codes, and payloads are not all alike", () => {
    expect(CODE).toEqual({ echo: 0, refused: 1, silent: 2, wrong: 3 });
    const p = payload(512);
    expect(new Set(p).size).toBeGreaterThan(100);
  });
});
