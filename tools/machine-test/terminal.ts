// What a program that draws a whole terminal has on it, from the bytes it wrote. It draws only the cells that changed, so
// its text without the cursor's moves is not what anybody saw.

const PART = /\x1b\[([0-9;?]*)([a-zA-Z])|\x1b\][^\x07]*\x07|\x1b[^[\]]|([^\x1b])/gu;

/** The last screen of `out` with anything on it, before its program gave the terminal back. */
export function lastScreen(out: string): string {
  let rows: string[][] = [];
  let last = "";
  let [row, col] = [0, 0];
  const text = () => rows.map((r) => Array.from(r, (c) => c ?? " ").join("").trimEnd()).join("\n").trimEnd();
  for (const [, args, act, char] of (out.split("\x1b[?1049l")[0] ?? "").matchAll(PART)) {
    if (act === "H") {
      const [r, c] = (args ?? "").split(";").map(Number);
      [row, col] = [(r || 1) - 1, (c || 1) - 1];
    } else if (act === "J") {
      last = text() || last;
      rows = [];
    } else if (char === "\r") col = 0;
    else if (char === "\n") row += 1;
    else if (char) (rows[row] ??= [])[col++] = char;
  }
  rows = Array.from(rows, (r) => r ?? []);
  return text() || last;
}
