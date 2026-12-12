import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { CHECKS, judge, render, slice } from "./checks";
import { parseArgs, proof, vars } from "./run";

const note = readFileSync(join(import.meta.dir, "../../docs/port/names/reachability.md"), "utf8");

describe("the checks", () => {
  test("each proves a row the note has, once", () => {
    const ids = CHECKS.map((c) => c.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const c of CHECKS) {
      const row = c.id.replace(/^R-/, "");
      expect(note).toContain(`| ${row} |`);
    }
  });

  test("a check that names a program it needs, or runs a container, says so", () => {
    for (const c of CHECKS) {
      const words = render(c.cmd, { doze: "doze", stack: "shop", dir: "/x", udp: "bun udp.ts" }).join(" ");
      if (/\bcontainers run\b|containers\/run\/docker\.sock/.test(words)) expect(c.engine).toBe(true);
      for (const p of ["aws", "kcat", "curl", "docker"]) {
        if (c.cmd[0] === p || words.startsWith(`${p} `)) expect(c.needs ?? []).toContain(p);
      }
    }
  });

  test("the engine's checks run only when asked", () => {
    expect(slice("mac", false).some((c) => c.engine)).toBe(false);
    expect(slice("mac", true).some((c) => c.engine)).toBe(true);
    expect(slice("mac", true, ["R-1.1"]).map((c) => c.id)).toEqual(["R-1.1"]);
    expect(slice("ci", false).length).toBeGreaterThan(0);
  });

  test("placeholders fill in, and {udp} becomes words of its own", () => {
    expect(render(["{udp}", "ask", "{stack}.doze", "{nope}"], { udp: "bun /r/udp.ts", stack: "shop" })).toEqual([
      "bun",
      "/r/udp.ts",
      "ask",
      "shop.doze",
      "{nope}",
    ]);
  });

  test("a listed gap that fails is a gap, and one that passes is fixed", () => {
    const gap = CHECKS.find((c) => c.id === "R-1.16");
    const plain = CHECKS.find((c) => c.id === "R-1.1");
    if (!gap || !plain) throw new Error("rows missing");
    const v = { stack: "shop" };
    expect(judge(gap, 2, "silent 2001", v)).toBe("gap");
    expect(judge(gap, 1, "refused 3", v)).toBe("fixed");
    expect(judge(plain, 0, "", v)).toBe("pass");
    expect(judge(plain, 1, "", v)).toBe("fail");
    const kafka = CHECKS.find((c) => c.id === "R-1.7");
    if (!kafka) throw new Error("R-1.7 missing");
    expect(judge(kafka, 0, " broker 1 at events.shop.doze:9092", v)).toBe("pass");
    expect(judge(kafka, 0, " broker 1 at 127.0.0.1:9092", v)).toBe("fail");
  });
});

describe("the runner", () => {
  test("mac needs a stack; where must be known", () => {
    expect(parseArgs(["--where", "mac"])).toBeTypeOf("string");
    expect(parseArgs(["--where", "moon"])).toBeTypeOf("string");
    expect(parseArgs(["--where", "vm", "--bogus"])).toBeTypeOf("string");
    const a = parseArgs(["--where", "mac", "--stack", "../doze-examples/shop", "--with-engine", "--only", "R-1.1,R-2.1"]);
    if (typeof a === "string") throw new Error(a);
    expect(a.engine).toBe(true);
    expect(a.only).toEqual(["R-1.1", "R-2.1"]);
    expect(vars(a).stack).toBe("shop");
  });

  test("the proof lists every check before the outputs", () => {
    const a = parseArgs(["--where", "ci"]);
    if (typeof a === "string") throw new Error(a);
    const [c] = slice("ci", false);
    if (!c) throw new Error("no ci check");
    const text = proof(a, [{ check: c, verdict: "pass", exit: 0, ms: 12, out: "ok\n" }], new Date(0));
    expect(text).toContain(`PASS    ${c.id}`);
    expect(text.indexOf(`PASS    ${c.id}`)).toBeLessThan(text.indexOf(`── ${c.id} exit 0`));
  });
});
