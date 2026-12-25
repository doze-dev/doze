import { expect, test } from "bun:test";
import { lastScreen } from "./terminal";

test("a cell that did not change is not drawn again, and is there all the same", () => {
  const first = "\x1b[?1049h\x1b[2J\x1b[1;1H\x1b[32mdb\x1b[0m localhost:23847\x1b[2;1Hqueue";
  // 23847 becomes 23949: the 3 and the 4 stay.
  const next = "\x1b[1;17H9\x1b[1;18H4\x1b[1;18H9";
  expect(lastScreen(first)).toBe("db localhost:23847\nqueue");
  expect(lastScreen(`${first}${next}\x1b[?1049l\x1b[1;1Hbye`)).toContain("queue");
  expect(lastScreen("\x1b[1;1Hlocalhost:23847\x1b[1;15H9")).toBe("localhost:23849");
});

test("a row nothing was drawn on is empty, and a screen that was cleared at the end is still told", () => {
  expect(lastScreen("\x1b[1;1Ha\x1b[3;2Hb")).toBe("a\n\n b");
  expect(lastScreen("\x1b[1;1Ha\x1b[2J")).toBe("a");
});
