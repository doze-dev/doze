// The reachability matrix as data (docs/port/names/reachability.md): one check per row that can be run, where it can
// be run, the command, and what "works" looks like. `run.ts` runs a slice of it; `checks.test.ts` holds every check to
// a row the note has.
//
// A command's words may hold:
//   {stack}  the stack's name (`shop` for doze-examples/shop)
//   {dir}    the stack's folder
//   {doze}   the doze binary to use (`doze` on PATH unless --doze)
//   {udp}    `bun <this repo>/tools/reach/udp.ts`

/** Where a check can run: CI's Linux runner, the Lima VM (root), or a real Mac (the owner's). */
export type Where = "ci" | "vm" | "mac";

/** The addressing the check is about (doze-bind's `Addressing`). */
export type Mode = "own" | "shared" | "off";

export interface Expect {
  /** The exit code that means it works (default 0). */
  exit?: number;
  /** A regular expression the output (stdout and stderr together) must match. */
  match?: string;
}

export interface Check {
  /** `R-<row>`, the row of the note it proves. */
  id: string;
  /** What it does, in a few words. */
  what: string;
  from: "mac" | "container" | "linux";
  proto: "tcp" | "udp";
  mode: Mode;
  where: Where;
  cmd: string[];
  expect: Expect;
  /** The note lists the row as a gap: a failure is the gap still open, a pass means the note must be updated. */
  gap?: string;
  /** Programs it needs on PATH; without one the check is skipped, not failed. */
  needs?: string[];
  /** It runs a container on the machine's engine: only with --with-engine. */
  engine?: boolean;
}

/** Runs `sh -c <script>`: for the checks that are a pipeline. */
const sh = (script: string): string[] => ["sh", "-c", script];

export const CHECKS: Check[] = [
  // ── A real Mac, against a running stack (read-only: connects, changes no file) ────────────────────────────────────
  {
    id: "R-1.1",
    what: "an engine module by name, TCP",
    from: "mac",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: sh("nc -z -G 2 db.{stack}.doze 5432 && nc -z -G 2 cache.{stack}.doze 6379"),
    expect: { exit: 0 },
    needs: ["nc"],
  },
  {
    id: "R-1.4",
    what: "the doze-cloud gateway by name hands back URLs by name",
    from: "mac",
    proto: "tcp",
    mode: "own",
    where: "mac",
    // doze-cloud takes any credentials; a shell with none of its own would stop the CLI before it asks.
    cmd: [
      "env",
      "AWS_ACCESS_KEY_ID=test",
      "AWS_SECRET_ACCESS_KEY=test",
      "aws",
      "--endpoint-url",
      "http://cloud.{stack}.doze:4566",
      "--region",
      "us-east-1",
      "sqs",
      "list-queues",
    ],
    expect: { exit: 0, match: "cloud\\.{stack}\\.doze:4566|^\\s*$" },
    needs: ["aws"],
  },
  {
    id: "R-1.7",
    what: "the Kafka broker by name advertises its name",
    from: "mac",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: ["kcat", "-L", "-m", "5", "-b", "events.{stack}.doze:9092"],
    expect: { exit: 0, match: "events\\.{stack}\\.doze:9092" },
    needs: ["kcat"],
  },
  {
    id: "R-1.10",
    what: "a stack's container by name",
    from: "mac",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: ["curl", "-sf", "-m", "10", "-o", "/dev/null", "http://search.{stack}.doze:7700/health"],
    expect: { exit: 0 },
    needs: ["curl"],
  },
  {
    id: "R-1.11",
    what: "a stack app by name through the front door",
    from: "mac",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: ["curl", "-s", "-m", "10", "-o", "/dev/null", "-w", "%{http_code}", "http://api.{stack}.doze/"],
    expect: { exit: 0, match: "^[1-4]\\d\\d$" },
    needs: ["curl"],
  },
  {
    id: "R-1.12",
    what: "the front door's https, trusted",
    from: "mac",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: ["curl", "-s", "-m", "10", "-o", "/dev/null", "-w", "%{http_code}", "https://api.{stack}.doze/"],
    expect: { exit: 0, match: "^[1-4]\\d\\d$" },
    needs: ["curl"],
  },
  {
    id: "R-1.16",
    what: "UDP to a port nothing registered on a name is refused at once",
    from: "mac",
    proto: "udp",
    mode: "own",
    where: "mac",
    cmd: ["{udp}", "ask", "{stack}.doze", "47999", "--wait", "2000"],
    expect: { exit: 1, match: "^refused \\d+$" },
    gap: "netd before 8 drops UDP without an answer: silence until netd 8 (step 6) is installed",
  },
  {
    id: "R-2.1",
    what: "a container reaches an engine module by name",
    from: "container",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: ["{doze}", "containers", "run", "--rm", "alpine:3", "nc", "-z", "-w", "5", "db.{stack}.doze", "5432"],
    expect: { exit: 0 },
    engine: true,
  },
  {
    id: "R-2.5",
    what: "Kafka by name from a container, and its advertised address",
    from: "container",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: ["{doze}", "containers", "run", "--rm", "edenhill/kcat:1.7.1", "-L", "-m", "5", "-b", "events.{stack}.doze:9092"],
    expect: { exit: 0, match: "events\\.{stack}\\.doze:9092" },
    engine: true,
  },
  {
    id: "R-7.5",
    what: "BuildKit pulls a remote FROM image",
    from: "container",
    proto: "tcp",
    mode: "own",
    where: "mac",
    cmd: sh(
      "export DOCKER_HOST=unix://$HOME/.doze/containers/run/docker.sock; d=$(mktemp -d) && printf 'FROM alpine:3\\nRUN true\\n' > $d/Dockerfile && docker build --no-cache --pull -t doze-reach-7-5 $d; r=$?; rm -rf $d; docker image rm doze-reach-7-5 >/dev/null 2>&1; exit $r",
    ),
    expect: { exit: 0 },
    engine: true,
    needs: ["docker"],
  },

  // ── The Lima VM (root, a throwaway zone) ─────────────────────────────────────────────────────────────────────────
  {
    id: "R-9.1",
    what: "Linux: a name through systemd-resolved, set up for a throwaway home",
    from: "linux",
    proto: "tcp",
    mode: "own",
    where: "vm",
    cmd: ["bash", "scripts/names-e2e-linux.sh"],
    expect: { exit: 0, match: "all passed" },
  },

  // ── CI's Linux runner, unprivileged ─────────────────────────────────────────────────────────────────────────────
  {
    id: "R-1.14",
    what: "the probe: UDP echo on this machine's loopback, and refused at once for a closed port",
    from: "linux",
    proto: "udp",
    mode: "off",
    where: "ci",
    cmd: ["bun", "test", "tools/reach/udp.test.ts"],
    expect: { exit: 0 },
  },
];

/** The checks for `where`, less those that run a container unless `engine`, less those not in `only` when given. */
export function slice(where: Where, engine: boolean, only: string[] = []): Check[] {
  return CHECKS.filter((c) => c.where === where && (engine || !c.engine) && (only.length === 0 || only.includes(c.id)));
}

/** A command's words with its placeholders filled in. */
export function render(cmd: string[], vars: Record<string, string>): string[] {
  const out: string[] = [];
  for (const w of cmd) {
    if (w === "{udp}" && vars.udp) {
      out.push(...vars.udp.split(" "));
      continue;
    }
    out.push(w.replace(/\{(\w+)\}/g, (all, k: string) => vars[k] ?? all));
  }
  return out;
}

/** How one run of a check went. */
export type Verdict = "pass" | "fail" | "gap" | "fixed" | "skipped";

/** The verdict for a check that exited `exit` and printed `out`. A known gap that fails is "gap"; one that passes is
 * "fixed", which means the note's row should change. */
export function judge(c: Check, exit: number, out: string, vars: Record<string, string>): Verdict {
  const want = c.expect.exit ?? 0;
  const pattern = c.expect.match ? new RegExp(render([c.expect.match], vars)[0] ?? "", "m") : null;
  const ok = exit === want && (pattern === null || pattern.test(out.trim()));
  if (c.gap) return ok ? "fixed" : "gap";
  return ok ? "pass" : "fail";
}
