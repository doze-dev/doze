import { expect, test } from "bun:test";
import { order, parse, random, Written } from "./shared-model";

test("a project's rows are exactly what it wrote", () => {
  const w = new Written("alpha");
  const [one, two] = [w.next(), w.next()];
  w.sure.add(one);
  w.maybe.add(two);
  expect(w.judge([one], 1, 1)).toEqual([]);
  // The lost answer is settled by what was read: it was not written, so it may not appear later.
  expect(w.judge([one, two], 1, 1)).toEqual([`alpha: ${two} was deleted, or never written, and is there`]);
});

test("a lost row, another project's, a repeated one and an extra migration are each said", () => {
  const w = new Written("alpha");
  w.sure.add("alpha-1");
  expect(w.judge([], 1, 1)).toEqual(["alpha: alpha-1 was written and is LOST"]);
  expect(w.judge(["alpha-1", "beta-1"], 1, 1)).toEqual(["alpha: beta-1 is ANOTHER PROJECT'S"]);
  expect(w.judge(["alpha-1", "alpha-1"], 1, 1)).toEqual(["alpha: alpha-1 is there twice"]);
  expect(w.judge(["alpha-1"], 2, 1)).toEqual(["alpha: its migration ran 2 times in this data, not 1"]);
  expect(w.judge(["alpha-1"], 1, 0)).toEqual(["alpha: the task behind its migration ran 0 times in this data, not 1"]);
});

test("what was deleted may not come back", () => {
  const w = new Written("alpha");
  const old = w.next();
  w.sure.add(old);
  w.emptied();
  expect(w.next()).not.toBe(old);
  expect(w.judge([old], 1, 1)).toHaveLength(1);
});

test("what was written while the data was deleted may be there or not", () => {
  const w = new Written("alpha");
  const [old, during] = [w.next(), w.next()];
  w.sure.add(old);
  w.sure.add(during);
  w.emptied(1);
  expect(w.judge([], 1, 1)).toEqual([]);
  expect(w.judge([during], 1, 1)).toHaveLength(1);
  const again = new Written("beta");
  again.sure.add(again.next());
  again.emptied(0);
  expect(again.judge(["beta-1"], 1, 1)).toEqual([]);
});

test("one seed is one order", () => {
  const names = ["a", "b", "c"];
  expect(order(names, 20, random(7))).toEqual(order(names, 20, random(7)));
  expect(order(names, 20, random(7))).not.toEqual(order(names, 20, random(8)));
  expect(new Set(order(names, 60, random(1))).size).toBe(3);
});

test("the command line", () => {
  expect(parse(["--doze", "d", "--set", "s", "--random", "5", "--seed", "9"], { seed: 1 })).toMatchObject({ random: 5, seed: 9 });
  expect(parse(["--doze", "d"], { seed: 1 })).toBe("--doze and --set are needed");
  expect(parse(["--doze", "d", "--set", "s", "--seed", "x"], { seed: 1 })).toContain("whole number");
  expect(parse(["--doze", "d", "--signals", "--set", "s"], { seed: 1 })).toMatchObject({ signals: true, keep: false });
  expect(parse(["--doze"], { seed: 1 })).toBe("--doze takes a value");
});
