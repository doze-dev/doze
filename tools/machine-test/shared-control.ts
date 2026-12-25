// The control socket of doze's own daemon for shared containers, for the shared-containers proof: no doze.hcl names that
// daemon, so no `doze` command reaches it by a path. One line of JSON is one frame each way.

import { connect } from "node:net";

export type Service = { name: string; state: string; conns?: number; used_by?: { name: string }[]; domain?: string; endpoint?: string };
export type Answer = { ok?: boolean; error?: string; instances?: Service[]; reset?: { deletes?: { name: string }[]; leaves?: { name: string; why?: string }[] } };

/** Asks `op` (of `db`, when given) of the daemon at `socket`. */
export function ask(socket: string, op: string, db?: string, more: object = {}): Promise<Answer> {
  return new Promise((done, failed) => {
    const c = connect(socket);
    let said = "";
    c.setEncoding("utf8");
    c.setTimeout(60_000, () => c.destroy(new Error(`no answer to ${op}`)));
    c.on("error", failed);
    c.on("close", () => failed(new Error(`the daemon hung up on ${op}: ${said}`)));
    c.on("connect", () => c.write(`${JSON.stringify({ hello: { proto: 2, client: "proof" } })}\n${JSON.stringify({ id: 1, op, db, ...more })}\n`));
    c.on("data", (text) => {
      said += text;
      for (const line of said.split("\n").slice(0, -1)) {
        const frame = JSON.parse(line) as { id?: number; response?: Answer };
        if (frame.id !== 1 || !frame.response) continue;
        done(frame.response);
        c.removeAllListeners("close");
        c.end();
        return;
      }
    });
  });
}
