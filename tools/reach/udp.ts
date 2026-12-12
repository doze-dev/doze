// The UDP probe of the reachability note (docs/port/names/reachability.md): one datagram, and what came of it.
//
//   bun tools/reach/udp.ts serve <host> <port>                       echo every datagram, and every TCP byte, back
//   bun tools/reach/udp.ts ask <host> <port> [--size N] [--wait MS]   send one datagram on a connected socket
//
// `ask` prints one line, `<outcome> <ms>`, and exits with the outcome's code:
//   echo     0  the same bytes came back
//   refused  1  the socket got ECONNREFUSED (an ICMP port unreachable): what 127.0.0.1 answers for a closed port
//   silent   2  nothing within --wait (default 2000 ms): what netd did for UDP before it translated it
//   wrong    3  something came back that was not the datagram
// A connected socket is what turns the ICMP into an error; an unconnected one would only ever see silence.

import { createSocket, type Socket } from "node:dgram";
import { createServer, type Server } from "node:net";

export type Outcome = "echo" | "refused" | "silent" | "wrong";

export const CODE: Record<Outcome, number> = { echo: 0, refused: 1, silent: 2, wrong: 3 };

/** The largest datagram IPv4 carries: 65,535 less the IP and UDP headers. */
export const MAX_DATAGRAM = 65_507;

/** `n` bytes that are not all alike, so a datagram cut short or reordered does not compare equal. */
export function payload(n: number): Buffer {
  const b = Buffer.alloc(n);
  for (let i = 0; i < n; i++) b[i] = (i * 31 + 7) & 0xff;
  return b;
}

export interface Asked {
  outcome: Outcome;
  ms: number;
}

/** Sends one datagram of `size` bytes to `host:port` on a connected socket and says what came of it. */
export async function ask(host: string, port: number, size = 32, waitMs = 2000): Promise<Asked> {
  const start = performance.now();
  const sock = createSocket("udp4");
  const sent = payload(size);
  const outcome = await new Promise<Outcome>((done) => {
    const timer = setTimeout(() => done("silent"), waitMs);
    const finish = (o: Outcome) => {
      clearTimeout(timer);
      done(o);
    };
    sock.on("error", (e: NodeJS.ErrnoException) => finish(e.code === "ECONNREFUSED" ? "refused" : "wrong"));
    sock.on("message", (m) => finish(m.equals(sent) ? "echo" : "wrong"));
    sock.connect(port, host, () => {
      sock.send(sent, (e) => {
        if (e) finish((e as NodeJS.ErrnoException).code === "ECONNREFUSED" ? "refused" : "wrong");
      });
    });
  });
  const ms = Math.round(performance.now() - start);
  await new Promise<void>((ok) => {
    try {
      sock.close(() => ok());
    } catch {
      ok();
    }
  });
  return { outcome, ms };
}

export interface Echo {
  port: number;
  close(): Promise<void>;
}

/** An echo server on `host:port` (0: any free port), UDP and TCP on the same number. */
export async function serve(host: string, port: number): Promise<Echo> {
  const tcp: Server = createServer((c) => c.pipe(c));
  const bound = await new Promise<number>((ok, no) => {
    tcp.once("error", no);
    tcp.listen(port, host, () => ok((tcp.address() as { port: number }).port));
  });
  const udp: Socket = createSocket("udp4");
  udp.on("message", (m, from) => udp.send(m, from.port, from.address));
  await new Promise<void>((ok, no) => {
    udp.once("error", no);
    udp.bind(bound, host, () => ok());
  });
  return {
    port: bound,
    close: () =>
      new Promise<void>((ok) => {
        udp.close(() => tcp.close(() => ok()));
      }),
  };
}

function usage(): never {
  console.error("usage: udp.ts serve <host> <port> | udp.ts ask <host> <port> [--size N] [--wait MS]");
  process.exit(64);
}

async function main(argv: string[]): Promise<void> {
  const [verb, host, portText, ...rest] = argv;
  const port = Number(portText);
  if (!host || !Number.isInteger(port) || port < 0 || port > 65_535) usage();
  if (verb === "serve") {
    const e = await serve(host, port);
    console.log(`echo on ${host}:${e.port} (udp and tcp)`);
    return;
  }
  if (verb !== "ask") usage();
  let size = 32;
  let wait = 2000;
  for (let i = 0; i < rest.length; i += 2) {
    const v = Number(rest[i + 1]);
    if (rest[i] === "--size" && Number.isInteger(v) && v >= 0 && v <= MAX_DATAGRAM) size = v;
    else if (rest[i] === "--wait" && Number.isInteger(v) && v > 0) wait = v;
    else usage();
  }
  const a = await ask(host, port, size, wait);
  console.log(`${a.outcome} ${a.ms}`);
  process.exit(CODE[a.outcome]);
}

if (import.meta.main) await main(process.argv.slice(2));
