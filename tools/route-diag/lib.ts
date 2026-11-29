// The route diagnostic's pure parts: its arguments, its trials, the only commands it may run as root (and the check
// that refuses anything else), a minimal DNS answer for its own names, scutil's listing, and the table. run.ts has the
// machine.

/** The parent every test domain sits under. Not registered: the public answer for it is NXDOMAIN (with .dev's SOA). */
export const PARENT = "doze-routediag.dev";
export const RESOLVER_DIR = "/etc/resolver";

/** A test domain: ten random lowercase letters and digits under PARENT, nothing else. */
const TEST_DOMAIN = /^[a-z0-9]{10}\.doze-routediag\.dev$/;

export function isTestDomain(d: string): boolean {
  return TEST_DOMAIN.test(d);
}

export function randomLabel(bytes: Uint8Array): string {
  const abc = "abcdefghijklmnopqrstuvwxyz0123456789";
  return [...bytes.slice(0, 10)].map((b) => abc[b % abc.length]).join("");
}

// ── Arguments ──────────────────────────────────────────────────────────────────────────────────────────────────────

export type Args = {
  dryRun: boolean;
  help: boolean;
  timeout: number;
  every: number;
  only: string[] | null;
  proofDir: string | null;
  syslog: boolean;
};

export function parseArgs(argv: string[]): Args {
  const a: Args = { dryRun: false, help: false, timeout: 90, every: 100, only: null, proofDir: null, syslog: true };
  for (let i = 0; i < argv.length; i++) {
    const [flag, inline] = argv[i].split(/=(.*)/s, 2);
    const take = () => {
      const v = inline ?? argv[++i];
      if (v === undefined || v === "") throw new Error(`${flag} needs a value`);
      return v;
    };
    switch (flag) {
      case "--dry-run":
        a.dryRun = true;
        break;
      case "-h":
      case "--help":
        a.help = true;
        break;
      case "--timeout":
        a.timeout = positive(flag, take());
        break;
      case "--every":
        a.every = positive(flag, take());
        break;
      case "--only": {
        const ids = take()
          .split(",")
          .map((s) => s.trim().toUpperCase())
          .filter(Boolean);
        const unknown = ids.filter((id) => !TRIALS.some((t) => t.id === id));
        if (unknown.length) throw new Error(`--only: no trial ${unknown.join(", ")} (there are ${TRIALS.map((t) => t.id).join(", ")})`);
        a.only = ids;
        break;
      }
      case "--proof-dir":
        a.proofDir = take();
        break;
      case "--no-syslog":
        a.syslog = false;
        break;
      default:
        throw new Error(`unknown argument ${argv[i]}`);
    }
  }
  return a;
}

function positive(flag: string, v: string): number {
  const n = Number(v);
  if (!Number.isFinite(n) || n <= 0) throw new Error(`${flag} wants a positive number, not ${v}`);
  return n;
}

// ── Trials ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Something done after the route is written (or removed), in order. */
export type Step =
  | { do: "hup" }
  | { do: "sleep"; ms: number }
  | { do: "flush" }
  | { do: "notify" }
  | { do: "poke" };

export type Trial = {
  id: string;
  title: string;
  /** Look the name up (dscacheutil and getaddrinfo) before the route is written: a public NXDOMAIN to cache. */
  prelookup: boolean;
  /** How the file appears: `printf > file` as doze writes it (created empty, then written), or a rename of a file
   *  already written (it appears whole). */
  write: "printf" | "rename";
  after: Step[];
  /** When the name lookups start: at once (as doze's settle does), or only once `scutil --dns` lists the route. */
  probes: "eager" | "after-scutil";
  /** A removal: the route is written and loaded first (write, HUP, all three answer), then the file goes and the
   *  timings are until each stops answering. */
  removal?: boolean;
};

export const TRIALS: Trial[] = [
  { id: "T1", title: "write, no HUP", prelookup: false, write: "printf", after: [], probes: "eager" },
  { id: "T2", title: "write, HUP at once (doze today)", prelookup: false, write: "printf", after: [{ do: "hup" }], probes: "eager" },
  {
    id: "T2L",
    title: "as T2, lookups only after scutil lists it",
    prelookup: false,
    write: "printf",
    after: [{ do: "hup" }],
    probes: "after-scutil",
  },
  {
    id: "T3",
    title: "write, wait 1 s, HUP",
    prelookup: false,
    write: "printf",
    after: [{ do: "sleep", ms: 1000 }, { do: "hup" }],
    probes: "eager",
  },
  { id: "T4", title: "lookup first, write, HUP at once", prelookup: true, write: "printf", after: [{ do: "hup" }], probes: "eager" },
  {
    id: "T5",
    title: "as T4, then dscacheutil -flushcache",
    prelookup: true,
    write: "printf",
    after: [{ do: "hup" }, { do: "flush" }],
    probes: "eager",
  },
  {
    id: "T6",
    title: "write, notifyutil network_change, no HUP",
    prelookup: false,
    write: "printf",
    after: [{ do: "notify" }],
    probes: "eager",
  },
  { id: "T8", title: "file renamed in whole, no HUP", prelookup: false, write: "rename", after: [], probes: "eager" },
  { id: "T9", title: "file renamed in whole, HUP at once", prelookup: false, write: "rename", after: [{ do: "hup" }], probes: "eager" },
  { id: "T10", title: "write, poke State:/Network/PrivateDNS", prelookup: false, write: "printf", after: [{ do: "poke" }], probes: "eager" },
  { id: "T7", title: "removal: rm, HUP at once (control)", prelookup: false, write: "printf", after: [{ do: "hup" }], probes: "eager", removal: true },
  { id: "T7N", title: "removal: rm, no HUP", prelookup: false, write: "printf", after: [], probes: "eager", removal: true },
];

// ── Root commands ──────────────────────────────────────────────────────────────────────────────────────────────────

/** A command run as root (`sudo -n` then argv), and why. */
export type RootCmd = { argv: string[]; why: string };

export const HUP: RootCmd = { argv: ["/usr/bin/killall", "-HUP", "mDNSResponder"], why: "have mDNSResponder reload" };
export const FLUSH: RootCmd = { argv: ["/usr/bin/dscacheutil", "-flushcache"], why: "flush the directory cache" };
/** configd told to re-read /etc/resolver: a notify of a key its IPMonitor watches (doze's scripts send the same line). */
export const POKE: RootCmd = {
  argv: ["/bin/sh", "-c", "printf 'notify State:/Network/PrivateDNS\\n' | /usr/sbin/scutil"],
  why: "have configd re-read /etc/resolver (notify State:/Network/PrivateDNS)",
};

export function routeText(port: number): string {
  return `nameserver 127.0.0.1\nport ${port}\n`;
}

/** Writes the route the way doze's trust script does (`printf ... > file`: created empty, then written). */
export function writeRoute(d: string, port: number): RootCmd {
  return {
    argv: ["/bin/sh", "-c", `printf 'nameserver 127.0.0.1\\nport ${port}\\n' > '${RESOLVER_DIR}/${d}'`],
    why: `write ${RESOLVER_DIR}/${d} as doze does`,
  };
}

/** Where root writes a route before renaming it in: beside /etc/resolver (same volume; configd reads every file inside
 *  it), in root's own /etc. Root writes it itself: nothing the person staged is ever moved or chowned as root (a file
 *  in a folder the person owns can be swapped for a symlink between the check and the command). */
export function tmpPath(d: string): string {
  return `/etc/.doze-routediag-${d}.tmp`;
}

/** Root writes the route whole to its temporary file, as doze's trust script does. */
export function writeTmp(d: string, port: number): RootCmd {
  return {
    argv: ["/bin/sh", "-c", `printf 'nameserver 127.0.0.1\\nport ${port}\\n' > '${tmpPath(d)}'`],
    why: `write ${tmpPath(d)} (root's own, beside ${RESOLVER_DIR})`,
  };
}

/** Puts the temporary file in place in one rename (same volume), so the route appears whole. */
export function renameRoute(d: string): RootCmd {
  return { argv: ["/bin/mv", "-f", tmpPath(d), `${RESOLVER_DIR}/${d}`], why: `rename it into ${RESOLVER_DIR}/${d}` };
}

/** Removes a temporary file a stopped run may have left. */
export function removeTmp(d: string): RootCmd {
  return { argv: ["/bin/rm", "-f", tmpPath(d)], why: `remove ${tmpPath(d)} if a run left it` };
}

export function removeRoute(d: string): RootCmd {
  return { argv: ["/bin/rm", "-f", `${RESOLVER_DIR}/${d}`], why: `remove ${RESOLVER_DIR}/${d}` };
}

/** What the run may do as root: its own domains' files and their temporary files beside /etc/resolver, a HUP, a flush.
 *  Everything else is refused. */
export type Allowed = { domains: string[]; port: number };

export function refusal(cmd: RootCmd, a: Allowed): string | null {
  if (a.domains.length === 0 || !a.domains.every(isTestDomain)) return "the run's domains are not all test domains";
  const same = (x: RootCmd) => x.argv.length === cmd.argv.length && x.argv.every((v, i) => v === cmd.argv[i]);
  if (same(HUP) || same(FLUSH) || same(POKE)) return null;
  for (const d of a.domains) {
    if ([writeRoute(d, a.port), removeRoute(d), writeTmp(d, a.port), renameRoute(d), removeTmp(d)].some(same)) return null;
  }
  return `refused: ${cmd.argv.join(" ")} is not one of the run's own commands`;
}

/** Every root command a run may issue, in the order its trials use them: printed before sudo is asked for. */
export function rootPlan(trials: { trial: Trial; domain: string }[], port: number): RootCmd[] {
  const out: RootCmd[] = [];
  for (const { trial, domain } of trials) {
    if (trial.write === "rename") out.push(writeTmp(domain, port), renameRoute(domain));
    else out.push(writeRoute(domain, port));
    if (trial.removal) out.push(HUP, removeRoute(domain));
    for (const s of trial.after) {
      if (s.do === "hup") out.push(HUP);
      if (s.do === "flush") out.push(FLUSH);
      if (s.do === "poke") out.push(POKE);
    }
    if (!trial.removal) out.push(removeRoute(domain), HUP);
    else if (!trial.after.some((s) => s.do === "hup")) out.push(HUP);
  }
  return out;
}

// ── DNS ────────────────────────────────────────────────────────────────────────────────────────────────────────────

export type Question = { id: number; name: string; type: number; end: number; rd: boolean; opcode: number };

/** The first question of a DNS query, or null for anything that is not one. */
export function parseQuery(b: Uint8Array): Question | null {
  if (b.length < 12) return null;
  const flags = (b[2] << 8) | b[3];
  if (flags & 0x8000) return null; // a response
  if (((b[4] << 8) | b[5]) < 1) return null;
  const labels: string[] = [];
  let i = 12;
  for (;;) {
    if (i >= b.length) return null;
    const n = b[i];
    if (n === 0) {
      i++;
      break;
    }
    if (n & 0xc0) return null; // no compression in a question
    if (i + 1 + n > b.length) return null;
    labels.push(new TextDecoder().decode(b.subarray(i + 1, i + 1 + n)));
    i += 1 + n;
  }
  if (i + 4 > b.length) return null;
  return {
    id: (b[0] << 8) | b[1],
    name: labels.join(".").toLowerCase(),
    type: (b[i] << 8) | b[i + 1],
    end: i + 4,
    rd: (flags & 0x0100) !== 0,
    opcode: (flags >> 11) & 0xf,
  };
}

export const A = 1;
export const RCODE = { ok: 0, nxdomain: 3, notimp: 4, refused: 5 } as const;

/** The answer for a query: A 127.0.0.1 for one of `ours` (TTL `ttl`), no data for its other types, REFUSED for any
 *  other name. Only the question is echoed (no EDNS). */
export function answer(q: Question, query: Uint8Array, ours: Set<string>, ttl = 1): Uint8Array {
  const question = query.subarray(12, q.end);
  const mine = ours.has(q.name);
  const rcode = q.opcode !== 0 ? RCODE.notimp : mine ? RCODE.ok : RCODE.refused;
  const withA = rcode === RCODE.ok && q.type === A;
  const rr = withA ? [0xc0, 0x0c, 0, A, 0, 1, (ttl >>> 24) & 255, (ttl >>> 16) & 255, (ttl >>> 8) & 255, ttl & 255, 0, 4, 127, 0, 0, 1] : [];
  const out = new Uint8Array(12 + question.length + rr.length);
  const flags = 0x8000 | (q.opcode << 11) | (mine ? 0x0400 : 0) | (q.rd ? 0x0100 : 0) | 0x0080 | rcode;
  out.set([q.id >> 8, q.id & 255, flags >> 8, flags & 255, 0, 1, 0, withA ? 1 : 0, 0, 0, 0, 0]);
  out.set(question, 12);
  out.set(rr, 12 + question.length);
  return out;
}

/** A query for `name`, type `type`: for the responder's self-check and the tests. */
export function query(name: string, type = A, id = 0x1234): Uint8Array {
  const parts: number[] = [id >> 8, id & 255, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
  for (const l of name.split(".")) {
    const bytes = new TextEncoder().encode(l);
    parts.push(bytes.length, ...bytes);
  }
  parts.push(0, type >> 8, type & 255, 0, 1);
  return new Uint8Array(parts);
}

/** The first A record's address in a response, or null. */
export function firstA(b: Uint8Array): string | null {
  if (b.length < 12 || (b[3] & 0x0f) !== 0 || ((b[6] << 8) | b[7]) === 0) return null;
  let i = 12;
  while (i < b.length && b[i] !== 0) i += b[i] + 1;
  i += 5; // the root label, type, class
  if (b[i] & 0xc0) i += 2;
  else {
    while (i < b.length && b[i] !== 0) i += b[i] + 1;
    i++;
  }
  if (i + 14 > b.length || ((b[i] << 8) | b[i + 1]) !== A) return null;
  return [...b.subarray(i + 10, i + 14)].join(".");
}

// ── What the system says ───────────────────────────────────────────────────────────────────────────────────────────

/** The domains `scutil --dns` lists a resolver for. */
export function scutilDomains(out: string): string[] {
  return [...out.matchAll(/^\s*domain\s*:\s*(\S+)\s*$/gm)].map((m) => m[1].toLowerCase().replace(/\.$/, ""));
}

/** Whether `dscacheutil -q host -a name` printed 127.0.0.1 for the name. */
export function dscacheResolves(out: string): boolean {
  return /^ip_address:\s*127\.0\.0\.1\s*$/m.test(out);
}

// ── The report ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** One trial's timings, ms after the route was written (or removed); null: not within the timeout. */
export type Result = {
  id: string;
  title: string;
  domain: string;
  scutil: number | null;
  responder: number | null;
  dscache: number | null;
  gai: number | null;
  note: string;
};

export function ms(v: number | null, timeout: number): string {
  return v === null ? `>${timeout}s` : `${Math.round(v)}`;
}

export function table(rows: Result[], timeout: number): string {
  const head = ["trial", "what", "scutil ms", "1st query ms", "dscacheutil ms", "getaddrinfo ms", "note"];
  const body = rows.map((r) => [
    r.id,
    r.title,
    ms(r.scutil, timeout),
    r.responder === null ? "—" : `${Math.round(r.responder)}`,
    ms(r.dscache, timeout),
    ms(r.gai, timeout),
    r.note,
  ]);
  const widths = head.map((h, i) => Math.max(h.length, ...body.map((b) => b[i].length)));
  const line = (cells: string[]) => cells.map((c, i) => c.padEnd(widths[i])).join("  ").trimEnd();
  return [line(head), line(widths.map((w) => "-".repeat(w))), ...body.map(line)].join("\n");
}

/** `route-diag-<local date and time>.log` (`-dry` before the extension for a dry run). */
export function proofFileName(d: Date, dry: boolean): string {
  const p = (n: number) => String(n).padStart(2, "0");
  const stamp = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}-${p(d.getHours())}-${p(d.getMinutes())}`;
  return `route-diag-${stamp}${dry ? "-dry" : ""}.log`;
}

export const shq = (s: string) => (/^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);
