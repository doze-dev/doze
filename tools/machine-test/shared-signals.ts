// Every request to stop that a daemon of the shared-containers proof got, and who sent it. Once (2026-12-25, seed 202, in
// kill-engine) three daemons were asked to stop at the same moment and nothing said by whom; with `--signals` the next
// time is told.

import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { run } from "./sys";

export class Signals {
  private constructor(
    readonly env: Record<string, string>,
    private readonly log: string,
    /** The programs whose signals are the proof's own. */
    private readonly ours: string[],
  ) {}

  /** Built into `work`; `ours` are the doze programs the proof runs. */
  static async build(work: string, ours: string[]): Promise<Signals> {
    if (process.platform !== "darwin") throw new Error("--signals needs a Mac");
    const lib = join(work, "signal-spy.dylib");
    const r = await run(["cc", "-dynamiclib", "-O1", "-o", lib, join(import.meta.dir, "signal-spy.c")]);
    if (r.code !== 0) throw new Error(`signal-spy.c: ${r.err}`);
    const log = join(work, "signals.txt");
    return new Signals({ DYLD_INSERT_LIBRARIES: lib, SPY_LOG: log }, log, [process.execPath, ...ours]);
  }

  /** The lines about a sender that is neither this proof nor a doze it runs. */
  strange(): string[] {
    if (!existsSync(this.log)) return [];
    const lines = readFileSync(this.log, "utf8").split("\n").filter(Boolean);
    return lines.filter((l) => {
      const sender = l.split(" <- ")[1]?.replace(/^\d+ /, "") ?? "";
      return !this.ours.includes(sender);
    });
  }
}
