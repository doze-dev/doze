import { describe, expect, test } from "bun:test";
import {
  type Allowed,
  answer,
  dscacheResolves,
  FLUSH,
  POKE,
  firstA,
  HUP,
  isTestDomain,
  parseArgs,
  parseQuery,
  proofFileName,
  query,
  RCODE,
  randomLabel,
  refusal,
  removeRoute,
  renameRoute,
  writeTmp,
  removeTmp,
  tmpPath,
  rootPlan,
  scutilDomains,
  table,
  TRIALS,
  writeRoute,
} from "./lib";

const D = "abcde12345.doze-routediag.dev";
const E = "zzzzz00000.doze-routediag.dev";
const allowed: Allowed = { domains: [D, E], port: 53123 };

describe("test domains", () => {
  test("only ten random characters under the test parent", () => {
    expect(isTestDomain(D)).toBe(true);
    expect(isTestDomain("doze")).toBe(false);
    expect(isTestDomain("doze-routediag.dev")).toBe(false);
    expect(isTestDomain("abcde12345.doze-routediag.dev/../doze")).toBe(false);
    expect(isTestDomain("ABCDE12345.doze-routediag.dev")).toBe(false);
    expect(isTestDomain("abcde1234.doze-routediag.dev")).toBe(false);
    expect(isTestDomain(`x${D}`)).toBe(false);
  });
  test("a random label makes one", () => {
    const l = randomLabel(new Uint8Array([0, 1, 2, 3, 4, 5, 6, 7, 8, 255, 9]));
    expect(l).toHaveLength(10);
    expect(isTestDomain(`${l}.doze-routediag.dev`)).toBe(true);
  });
});

describe("root commands", () => {
  test("the run's own commands pass", () => {
    for (const c of [HUP, FLUSH, POKE, writeRoute(D, 53123), removeRoute(E), writeTmp(D, 53123), renameRoute(D), removeTmp(E)]) {
      expect(refusal(c, allowed)).toBeNull();
    }
  });
  test("anything else is refused", () => {
    const bad = [
      removeRoute("doze"),
      { argv: ["/bin/rm", "-f", "/etc/resolver/doze"], why: "" },
      { argv: ["/bin/rm", "-rf", `/etc/resolver/${D}`], why: "" },
      { argv: ["/bin/rm", "-f", `/etc/resolver/${D}`, "/etc/resolver/doze"], why: "" },
      writeRoute(D, 5323), // another port: not the run's responder
      writeRoute("other12345.doze-routediag.dev", 53123), // a test domain, but not this run's
      writeTmp(D, 5323), // another port
      renameRoute("other12345.doze-routediag.dev"),
      { argv: ["/usr/bin/killall", "mDNSResponder"], why: "" },
      { argv: ["/bin/sh", "-c", "rm -rf ~/.doze"], why: "" },
      { argv: ["/bin/sh", "-c", "printf 'notify State:/Network/Global/DNS\\n' | /usr/sbin/scutil"], why: "" },
      { argv: ["/bin/sh", "-c", "printf 'remove State:/Network/PrivateDNS\\n' | /usr/sbin/scutil"], why: "" },
      { argv: ["/usr/sbin/scutil", "--set", "HostName", "x"], why: "" },
    ];
    for (const c of bad) expect(refusal(c, allowed)).not.toBeNull();
  });
  test("a run whose domains are not its own refuses everything", () => {
    expect(refusal(HUP, { ...allowed, domains: ["doze"] })).not.toBeNull();
    expect(refusal(HUP, { ...allowed, domains: [] })).not.toBeNull();
  });
  test("nothing the person staged is ever moved or chowned as root", () => {
    // The old form: a user-owned file in /private/tmp, chowned and renamed by root (a symlink swapped in between the
    // check and the command would have root chown or move whatever it points at).
    const staged = `/private/tmp/route-diag.Ab12Cd/${D}`;
    for (const c of [
      { argv: ["/usr/sbin/chown", "root:wheel", staged], why: "" },
      { argv: ["/usr/sbin/chown", "root:wheel", tmpPath(D)], why: "" },
      { argv: ["/bin/mv", "-f", staged, `/etc/resolver/${D}`], why: "" },
      { argv: ["/bin/mv", "-f", `/tmp/${D}`, `/etc/resolver/${D}`], why: "" },
      { argv: ["/bin/cp", tmpPath(D), `/etc/resolver/${D}`], why: "" },
    ]) {
      expect(refusal(c, allowed)).not.toBeNull();
    }
    // What root does instead: writes its own file in /etc, then renames it.
    expect(tmpPath(D)).toBe(`/etc/.doze-routediag-${D}.tmp`);
    expect(writeTmp(D, 53123).argv).toEqual(["/bin/sh", "-c", `printf 'nameserver 127.0.0.1\\nport 53123\\n' > '/etc/.doze-routediag-${D}.tmp'`]);
    expect(renameRoute(D).argv).toEqual(["/bin/mv", "-f", tmpPath(D), `/etc/resolver/${D}`]);
  });
  test("writes the route as doze's trust script does", () => {
    expect(writeRoute(D, 53123).argv).toEqual(["/bin/sh", "-c", `printf 'nameserver 127.0.0.1\\nport 53123\\n' > '/etc/resolver/${D}'`]);
  });
  test("the plan holds only allowed commands, and removes every file it writes", () => {
    const plan = TRIALS.map((trial, i) => ({ trial, domain: `${String(i).padStart(10, "a")}.doze-routediag.dev` }));
    const a: Allowed = { ...allowed, domains: plan.map((p) => p.domain) };
    const cmds = rootPlan(plan, 53123);
    expect(cmds.some((c) => c.argv[0] === "/usr/sbin/chown")).toBe(false);
    for (const c of cmds) expect(refusal(c, a)).toBeNull();
    for (const p of plan) {
      const writes = cmds.filter((c) => c.argv.at(-1) === `/etc/resolver/${p.domain}` && c.argv[0] === "/bin/mv").length
        + cmds.filter((c) => c.argv[2]?.endsWith(`'/etc/resolver/${p.domain}'`)).length;
      const removes = cmds.filter((c) => c.argv[0] === "/bin/rm" && c.argv.at(-1) === `/etc/resolver/${p.domain}`).length;
      expect(writes).toBe(1);
      expect(removes).toBe(1);
    }
    expect(cmds.at(-1)).toEqual(HUP);
  });
});

describe("dns", () => {
  const ours = new Set([D]);
  test("answers A 127.0.0.1 for its own name", () => {
    const q = query(D, 1, 0xbeef);
    const p = parseQuery(q);
    expect(p).toMatchObject({ id: 0xbeef, name: D, type: 1, rd: true, opcode: 0 });
    const r = answer(p!, q, ours);
    expect([r[0], r[1]]).toEqual([0xbe, 0xef]);
    expect(r[2] & 0x80).toBe(0x80); // QR
    expect(r[2] & 0x04).toBe(0x04); // AA
    expect(r[3] & 0x0f).toBe(RCODE.ok);
    expect(firstA(r)).toBe("127.0.0.1");
  });
  test("the name is matched without case", () => {
    const q = query(D.toUpperCase());
    expect(firstA(answer(parseQuery(q)!, q, ours))).toBe("127.0.0.1");
  });
  test("no data for its name's other types, refused for other names", () => {
    const aaaa = query(D, 28);
    const r = answer(parseQuery(aaaa)!, aaaa, ours);
    expect(r[3] & 0x0f).toBe(RCODE.ok);
    expect((r[6] << 8) | r[7]).toBe(0);
    const other = query("example.com");
    const o = answer(parseQuery(other)!, other, ours);
    expect(o[3] & 0x0f).toBe(RCODE.refused);
    expect(firstA(o)).toBeNull();
  });
  test("drops what is not a query", () => {
    expect(parseQuery(new Uint8Array(5))).toBeNull();
    const resp = query(D);
    resp[2] |= 0x80;
    expect(parseQuery(resp)).toBeNull();
    expect(parseQuery(query(D).subarray(0, 20))).toBeNull();
    const ptr = query(D);
    ptr[12] = 0xc0;
    expect(parseQuery(ptr)).toBeNull();
  });
});

describe("what the system says", () => {
  test("scutil --dns domains", () => {
    const out = `DNS configuration\n\nresolver #8\n  domain   : doze\n  nameserver[0] : 127.0.0.1\n\nresolver #9\n  domain   : ${D}\n  port     : 5323\n\nDNS configuration (for scoped queries)\n`;
    expect(scutilDomains(out)).toEqual(["doze", D]);
  });
  test("dscacheutil's answer", () => {
    expect(dscacheResolves(`name: ${D}\nip_address: 127.0.0.1\n`)).toBe(true);
    expect(dscacheResolves("")).toBe(false);
    expect(dscacheResolves("ip_address: 127.0.0.10\n")).toBe(false);
  });
});

describe("arguments and report", () => {
  test("defaults and flags", () => {
    expect(parseArgs([])).toEqual({ dryRun: false, help: false, timeout: 90, every: 100, only: null, proofDir: null, syslog: true });
    expect(parseArgs(["--dry-run", "--only", "t2,T8", "--timeout=30", "--proof-dir", "/p", "--no-syslog"])).toMatchObject({
      dryRun: true,
      only: ["T2", "T8"],
      timeout: 30,
      proofDir: "/p",
      syslog: false,
    });
    expect(() => parseArgs(["--only", "T99"])).toThrow("no trial T99");
    expect(() => parseArgs(["--timeout", "0"])).toThrow("positive");
    expect(() => parseArgs(["--bogus"])).toThrow("unknown");
  });
  test("the table", () => {
    const t = table(
      [{ id: "T2", title: "write, HUP", domain: D, scutil: 57012.4, responder: 57100, dscache: null, gai: 57300, note: "hup done +3" }],
      90,
    );
    expect(t.split("\n")[0]).toMatch(/^trial\s+what\s+scutil ms\s+1st query ms/);
    expect(t).toContain("57012");
    expect(t).toContain(">90s");
  });
  test("the proof log's name", () => {
    expect(proofFileName(new Date(2026, 10, 29, 10, 5), false)).toBe("route-diag-2026-11-29-10-05.log");
    expect(proofFileName(new Date(2026, 10, 29, 10, 5), true)).toBe("route-diag-2026-11-29-10-05-dry.log");
  });
});
