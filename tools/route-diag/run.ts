// Why does a route doze trust writes to /etc/resolver take about a minute to resolve on macOS, when a removal takes a
// second? Each trial writes a route for a fresh test domain (<10 random>.doze-routediag.dev) pointing at a tiny DNS
// responder this run serves on 127.0.0.1, and times, every 100 ms for up to 90 s:
//   scutil --dns listing the route (configd has read the file), the responder's first query for the name
//   (mDNSResponder uses the route), dscacheutil -q host and getaddrinfo answering 127.0.0.1.
// The trials vary what follows the write (HUP at once, HUP a second later, a flush, a network-change notification,
// nothing), whether the name was looked up first, and whether the file appears whole (a rename) or as doze writes it
// (created empty, then written). Two removals are the control.
//
//   bun tools/route-diag/run.ts [--dry-run] [--only T2,T8] [--timeout 90] [--every 100] [--proof-dir DIR] [--no-syslog]
//
// Run it as yourself: it asks for sudo once (sudo -v, kept alive for the run). As root it only writes, renames and
// removes /etc/resolver/<its own test domains>, HUPs mDNSResponder and flushes the directory cache: every root
// command is printed before the password is asked for, and checked against that list before it runs. It never
// touches /etc/resolver/doze, ~/.doze or a running daemon. Each trial removes its file (and HUPs); a trap does the same
// on Ctrl-C, a signal or a failure. --dry-run prints the root commands and runs none.

import { existsSync, mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import {
  type Allowed,
  dscacheResolves,
  FLUSH,
  firstA,
  HUP,
  answer,
  parseArgs,
  parseQuery,
  proofFileName,
  query,
  RESOLVER_DIR,
  type Result,
  type RootCmd,
  randomLabel,
  refusal,
  removeRoute,
  renameRoute,
  chownStaged,
  rootPlan,
  routeText,
  scutilDomains,
  shq,
  table,
  type Trial,
  TRIALS,
  writeRoute,
} from "./lib";

const repo = resolve(import.meta.dir, "..", "..");
const proof: string[] = [];
const say = (line = "") => {
  console.log(line);
  proof.push(line);
};
const note = (line: string) => proof.push(`${new Date().toISOString().slice(11, 23)} ${line}`);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

type Ran = { code: number; out: string; err: string };

async function run(cmd: string[], o: { tty?: boolean; log?: boolean; timeoutMs?: number } = {}): Promise<Ran> {
  if (o.log !== false) note(`$ ${cmd.map(shq).join(" ")}`);
  const p = Bun.spawn(cmd, { stdin: o.tty ? "inherit" : "ignore", stdout: "pipe", stderr: "pipe" });
  const timer = o.timeoutMs ? setTimeout(() => p.kill(), o.timeoutMs) : undefined;
  const [out, err] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
  const code = await p.exited;
  if (timer) clearTimeout(timer);
  if (o.log !== false) note(`  → exit ${code}${(out + err).trim() ? `: ${(out + err).trim().replace(/\n/g, " | ").slice(0, 400)}` : ""}`);
  return { code, out, err };
}

// ── The responder ──────────────────────────────────────────────────────────────────────────────────────────────────

type Seen = { at: number; name: string; type: number };
const seen: Seen[] = [];

async function responder(ours: Set<string>) {
  return Bun.udpSocket({
    hostname: "127.0.0.1",
    port: 0,
    socket: {
      data(sock, buf, port, addr) {
        const q = parseQuery(buf);
        if (!q) return;
        seen.push({ at: performance.now(), name: q.name, type: q.type });
        sock.send(answer(q, buf, ours), port, addr);
      },
    },
  });
}

/** Asks the responder for `name` the way a resolver would: its own answer, before anything relies on it. */
async function selfCheck(port: number, name: string): Promise<string | null> {
  let got: string | null = null;
  const client = await Bun.udpSocket({
    hostname: "127.0.0.1",
    port: 0,
    socket: {
      data(_s, buf) {
        got = firstA(buf);
      },
    },
  });
  client.send(query(name), port, "127.0.0.1");
  for (let i = 0; i < 20 && got === null; i++) await sleep(50);
  client.close();
  return got;
}

// ── Probes ─────────────────────────────────────────────────────────────────────────────────────────────────────────

const GAI = `Bun.dns.lookup(process.argv[1], { backend: "getaddrinfo" }).then(
  (a) => process.exit(a.some((x) => x.address === "127.0.0.1") ? 0 : 1),
  () => process.exit(1))`;

const probes = {
  scutil: async (d: string) => scutilDomains((await run(["/usr/sbin/scutil", "--dns"], { log: false })).out).includes(d),
  dscache: async (d: string) =>
    dscacheResolves((await run(["/usr/bin/dscacheutil", "-q", "host", "-a", "name", d], { log: false, timeoutMs: 10_000 })).out),
  // A fresh process each time: libc getaddrinfo, as Rust's to_socket_addrs (doze's settle) asks, with no cache of bun's.
  gai: async (d: string) => (await run([process.execPath, "-e", GAI, d], { log: false, timeoutMs: 10_000 })).code === 0,
};
type Probe = keyof typeof probes;

/** Polls the three probes from `t0` until each shows `present` (or, for a removal, stops showing it), or the timeout.
 *  The time is when the probe's answer came back. */
async function measure(
  d: string,
  t0: number,
  o: { present: boolean; mode: Trial["probes"]; timeoutMs: number; everyMs: number },
): Promise<Record<Probe, number | null>> {
  const done: Record<Probe, number | null> = { scutil: null, dscache: null, gai: null };
  const busy = new Set<Probe>();
  const pending: Promise<void>[] = [];
  const all = () => (Object.keys(done) as Probe[]).every((k) => done[k] !== null);
  while (!all() && performance.now() - t0 < o.timeoutMs) {
    for (const k of Object.keys(probes) as Probe[]) {
      if (done[k] !== null || busy.has(k)) continue;
      if (k !== "scutil" && o.mode === "after-scutil" && done.scutil === null) continue;
      busy.add(k);
      pending.push(
        probes[k](d).then((yes) => {
          busy.delete(k);
          if (yes === o.present && done[k] === null && performance.now() - t0 <= o.timeoutMs) {
            done[k] = performance.now() - t0;
            note(`  ${k} ${o.present ? "answers" : "stopped answering"} at +${Math.round(done[k] as number)} ms`);
          }
        }),
      );
    }
    await sleep(o.everyMs);
  }
  await Promise.all(pending);
  return done;
}

// ── Root ───────────────────────────────────────────────────────────────────────────────────────────────────────────

const placed = new Set<string>(); // domains whose file this run put in /etc/resolver and has not removed

async function asRoot(cmd: RootCmd, allowed: Allowed): Promise<Ran> {
  const why = refusal(cmd, allowed);
  if (why) throw new Error(why);
  const r = await run(["sudo", "-n", ...cmd.argv]);
  if (r.code !== 0) throw new Error(`as root, ${cmd.argv.join(" ")} failed (exit ${r.code}): ${r.err.trim()}`);
  for (const d of allowed.domains) {
    const target = `${RESOLVER_DIR}/${d}`;
    if (cmd.argv.at(-1) === target || cmd.argv[2]?.endsWith(`> '${target}'`)) {
      if (cmd.argv[0] === "/bin/rm") placed.delete(d);
      else placed.add(d);
    }
  }
  return r;
}

async function cleanup(allowed: Allowed): Promise<void> {
  if (placed.size === 0) return;
  say(`==> cleanup: removing ${[...placed].map((d) => `${RESOLVER_DIR}/${d}`).join(", ")}`);
  for (const d of [...placed]) {
    try {
      await asRoot(removeRoute(d), allowed);
    } catch (e) {
      say(`  ✗ ${(e as Error).message}: remove it by hand with sudo rm -f ${RESOLVER_DIR}/${d}`);
    }
  }
  await asRoot(HUP, allowed).catch(() => {});
}

// ── Trials ─────────────────────────────────────────────────────────────────────────────────────────────────────────

type Ctx = { allowed: Allowed; timeoutMs: number; everyMs: number; staging: string; renameOk: boolean };

async function put(t: Trial, d: string, c: Ctx): Promise<number> {
  if (t.write === "rename") {
    const staged = `${c.staging}/${d}`;
    await asRoot(chownStaged(staged), c.allowed);
    await asRoot(renameRoute(staged, d), c.allowed);
  } else {
    await asRoot(writeRoute(d, c.allowed.port), c.allowed);
  }
  return performance.now();
}

async function steps(t: Trial, t0: number, c: Ctx): Promise<string[]> {
  const notes: string[] = [];
  for (const s of t.after) {
    if (s.do === "sleep") await sleep(s.ms);
    else if (s.do === "hup") await asRoot(HUP, c.allowed);
    else if (s.do === "flush") await asRoot(FLUSH, c.allowed);
    else await run(["/usr/bin/notifyutil", "-p", "com.apple.system.config.network_change"]);
    notes.push(`${s.do === "sleep" ? `slept ${s.ms}` : s.do} done +${Math.round(performance.now() - t0)}`);
  }
  return notes;
}

async function trial(t: Trial, d: string, c: Ctx): Promise<Result> {
  const res: Result = { id: t.id, title: t.title, domain: d, scutil: null, responder: null, dscache: null, gai: null, note: "" };
  say(`\n── ${t.id}: ${t.title} · ${d} · ${new Date().toISOString()}`);
  if (t.write === "rename" && !c.renameOk) {
    res.note = "skipped: staging is not on /etc's volume, a rename would be a copy";
    say(`  ${res.note}`);
    return res;
  }
  const notes: string[] = [];
  if (t.prelookup) {
    const [ds, gai] = await Promise.all([probes.dscache(d), probes.gai(d)]);
    notes.push(`before: dscacheutil ${ds ? "yes" : "no"}, getaddrinfo ${gai ? "yes" : "no"}`);
  }
  const opts = { mode: t.probes, timeoutMs: c.timeoutMs, everyMs: c.everyMs };
  if (t.removal) {
    const w = await put(t, d, c);
    await asRoot(HUP, c.allowed);
    const loaded = await measure(d, w, { ...opts, present: true, mode: "eager" });
    notes.push(`loaded first: scutil ${fmt(loaded.scutil)}, dscacheutil ${fmt(loaded.dscache)}, getaddrinfo ${fmt(loaded.gai)}`);
    if (loaded.scutil === null || loaded.dscache === null || loaded.gai === null) {
      res.note = `${notes.join("; ")}; never fully loaded, removal not timed`;
      await finish(t, d, c);
      return res;
    }
    await asRoot(removeRoute(d), c.allowed);
    const t0 = performance.now();
    notes.push(...(await steps(t, t0, c)));
    const gone = await measure(d, t0, { ...opts, present: false });
    Object.assign(res, { scutil: gone.scutil, dscache: gone.dscache, gai: gone.gai });
    res.note = notes.join("; ");
    await finish(t, d, c);
    return res;
  }
  const t0 = await put(t, d, c);
  const queried = seen.length;
  const [after, got] = await Promise.all([steps(t, t0, c), measure(d, t0, { ...opts, present: true })]);
  notes.push(...after);
  const first = seen.slice(queried).find((q) => q.name === d);
  Object.assign(res, { scutil: got.scutil, dscache: got.dscache, gai: got.gai, responder: first ? first.at - t0 : null });
  res.note = notes.join("; ");
  say(`  scutil ${fmt(res.scutil)} · 1st query ${fmt(res.responder)} · dscacheutil ${fmt(res.dscache)} · getaddrinfo ${fmt(res.gai)}`);
  await finish(t, d, c);
  return res;
}

const fmt = (v: number | null) => (v === null ? "never" : `${Math.round(v)} ms`);

/** The trial's file goes (and a HUP), then a wait until scutil no longer lists it, so trials do not overlap. */
async function finish(t: Trial, d: string, c: Ctx): Promise<void> {
  if (placed.has(d)) await asRoot(removeRoute(d), c.allowed);
  await asRoot(HUP, c.allowed);
  const start = performance.now();
  while (performance.now() - start < 15_000 && (await probes.scutil(d))) await sleep(200);
  if (await probes.scutil(d)) say(`  ! ${t.id}: scutil still lists ${d} 15 s after its file went`);
  await sleep(1500);
}

// ── Main ───────────────────────────────────────────────────────────────────────────────────────────────────────────

const USAGE = `usage: bun tools/route-diag/run.ts [--dry-run] [--only T2,T8] [--timeout S] [--every MS] [--proof-dir DIR] [--no-syslog]

Times how long macOS takes to use a new /etc/resolver route, per trial (each on a fresh test domain):
${TRIALS.map((t) => `  ${t.id.padEnd(4)} ${t.title}`).join("\n")}

  --dry-run    print the commands it would run as root, and run none
  --only       a comma-separated list of trials (default: all, about ${TRIALS.length * 1.5} min at worst)
  --timeout    seconds each trial waits (default 90)
  --every      ms between polls (default 100)
  --proof-dir  where the proof log goes (default: ../proof beside the repo, else a temp folder)
  --no-syslog  skip the configd/mDNSResponder unified log excerpt`;

async function main(): Promise<number> {
  let args;
  try {
    args = parseArgs(Bun.argv.slice(2));
  } catch (e) {
    console.error(`route-diag: ${(e as Error).message}\n\n${USAGE}`);
    return 2;
  }
  if (args.help) {
    console.log(USAGE);
    return 0;
  }
  if (process.platform !== "darwin") return refuse("macOS only");
  if (process.getuid?.() === 0) return refuse("run it as yourself, not under sudo: it asks for sudo itself");
  if (!existsSync(RESOLVER_DIR)) return refuse(`${RESOLVER_DIR} does not exist: the run would have to create it, which it does not do`);

  const chosen = TRIALS.filter((t) => !args.only || args.only.includes(t.id));
  const plan = chosen.map((trial) => ({ trial, domain: `${randomLabel(crypto.getRandomValues(new Uint8Array(10)))}.doze-routediag.dev` }));
  const domains = plan.map((p) => p.domain);
  for (const d of domains) if (existsSync(`${RESOLVER_DIR}/${d}`)) return refuse(`${RESOLVER_DIR}/${d} exists already; not touching it`);

  const sock = await responder(new Set(domains));
  const port = sock.port;
  const check = await selfCheck(port, domains[0]);
  if (check !== "127.0.0.1") return refuse(`the test responder on 127.0.0.1:${port} did not answer its own name (got ${check})`);

  const staging = mkdtempSync("/private/tmp/route-diag.");
  const renameOk = statSync(staging).dev === statSync(RESOLVER_DIR).dev;
  for (const p of plan) if (p.trial.write === "rename") writeFileSync(join(staging, p.domain), routeText(port), { mode: 0o644 });
  const allowed: Allowed = { domains, port, staging };
  const roots = rootPlan(plan, port, staging);
  for (const r of roots) {
    const why = refusal(r, allowed);
    if (why) return refuse(`internal: the plan holds a command the check refuses (${why})`);
  }

  const started = new Date();
  const sw = (await run(["/usr/bin/sw_vers"])).out.trim().replace(/\n/g, " · ").replace(/\s+/g, " ");
  say(`doze route diagnostic · ${sw} · ${started.toISOString()}${args.dryRun ? " · DRY RUN" : ""}`);
  say(`  responder   127.0.0.1:${port} (UDP), answers A 127.0.0.1 for the run's domains only`);
  say(`  staging     ${staging}${renameOk ? "" : " (NOT on /etc's volume: rename trials are skipped)"}`);
  say(`  polls       every ${args.every} ms, up to ${args.timeout} s per trial`);
  say(`  routes now  ${scutilDomains((await run(["/usr/sbin/scutil", "--dns"])).out).join(", ")}`);
  say("\nTrials (each on its own new domain):");
  for (const p of plan) say(`  ${p.trial.id.padEnd(4)} ${p.domain}  ${p.trial.title}`);
  say("\nAs root (sudo -n), and nothing else; each command is checked against this list before it runs:");
  for (const r of roots) say(`  sudo ${r.argv.map(shq).join(" ")}    # ${r.why}`);
  say(`\nAs you: scutil --dns, dscacheutil -q host -a name <domain>, bun getaddrinfo lookups, notifyutil -p com.apple.system.config.network_change${args.syslog ? ", log show (configd and mDNSResponder, the run's minutes)" : ""}.`);
  say(`Never touched: ${RESOLVER_DIR}/doze, any other ${RESOLVER_DIR} file, ~/.doze, running daemons.`);

  const proofDir = args.proofDir ?? (existsSync(join(repo, "..", "proof")) ? join(repo, "..", "proof") : join(tmpdir(), "route-diag"));
  const proofFile = join(resolve(proofDir), proofFileName(started, args.dryRun));
  const writeProof = () => {
    mkdirSync(dirname(proofFile), { recursive: true });
    writeFileSync(proofFile, `${proof.join("\n")}\n`);
    console.log(`\nproof log: ${proofFile}`);
  };

  if (args.dryRun) {
    sock.close();
    rmSync(staging, { recursive: true, force: true });
    say("\nDry run: nothing ran as root.");
    writeProof();
    return 0;
  }

  say("\n==> sudo, once for the run");
  if ((await run(["sudo", "-v"], { tty: true })).code !== 0) return refuse("sudo was refused; nothing was changed");
  const keepalive = setInterval(() => Bun.spawn(["sudo", "-n", "-v"], { stdin: "ignore", stdout: "ignore", stderr: "ignore" }), 30_000);

  const c: Ctx = { allowed, timeoutMs: args.timeout * 1000, everyMs: args.every, staging, renameOk };
  const results: Result[] = [];
  const t00 = performance.now();
  let finished = false;
  const done = async (code: number): Promise<number> => {
    if (finished) return code;
    finished = true;
    await cleanup(allowed);
    clearInterval(keepalive);
    sock.close();
    rmSync(staging, { recursive: true, force: true });
    const left = domains.filter((d) => existsSync(`${RESOLVER_DIR}/${d}`));
    say(left.length ? `\n✗ still there: ${left.join(", ")}` : `\n✓ no test route left in ${RESOLVER_DIR}`);
    say(`\n${table(results, args.timeout)}`);
    say("\nResponder queries per domain (ms after the run started, type):");
    for (const d of domains) {
      const qs = seen.filter((q) => q.name === d);
      say(`  ${d}: ${qs.length ? qs.slice(0, 12).map((q) => `${Math.round(q.at - t00)}/${q.type}`).join(" ") : "none"}${qs.length > 12 ? ` … (${qs.length})` : ""}`);
    }
    if (args.syslog) await syslog(started, proofFile);
    writeProof();
    return code;
  };
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"] as const) {
    process.on(sig, () => {
      say(`\n==> ${sig}: cleaning up`);
      void done(130).then((code) => process.exit(code));
    });
  }
  try {
    for (const p of plan) results.push(await trial(p.trial, p.domain, c));
  } catch (e) {
    say(`\n==> stopped: ${(e as Error).message}`);
    return done(1);
  }
  return done(0);
}

/** configd's and mDNSResponder's own log for the run's minutes, beside the proof log. */
async function syslog(started: Date, proofFile: string): Promise<void> {
  const fmtDate = (d: Date) => {
    const p = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  };
  const file = proofFile.replace(/\.log$/, "-syslog.log");
  const r = await run(
    [
      "/usr/bin/log",
      "show",
      "--style",
      "compact",
      "--info",
      "--start",
      fmtDate(started),
      "--end",
      fmtDate(new Date()),
      "--predicate",
      'process == "configd" OR process == "mDNSResponder" OR eventMessage CONTAINS[c] "resolver"',
    ],
    { log: false, timeoutMs: 180_000 },
  );
  writeFileSync(file, r.out + (r.err ? `\n[stderr]\n${r.err}` : ""));
  say(`syslog excerpt: ${file} (${r.out.split("\n").length} lines)`);
}

function refuse(why: string): number {
  console.error(`route-diag: ${why}`);
  return 2;
}

process.exit(await main());
