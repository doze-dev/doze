import { describe, expect, test } from "bun:test";
import { bytes, span, stamp, timeoutText } from "./kafka";
import { messagesQuery, messagesSearch, partitionsOf, recordAt, timeMs, topicsSearch, whole } from "./topic-search";

describe("the Topics search params", () => {
  test("a hand-edited address keeps only what can be used", () => {
    expect(messagesSearch({ partition: "2,0,x,2", offset: "-1", isolation: "dirty", record: "1:16050", mode: "tail", limit: 500 })).toEqual({
      dialog: undefined,
      partition: "0,2",
      offset: undefined,
      time: undefined,
      key: undefined,
      isolation: undefined,
      limit: undefined,
      record: "1:16050",
      mode: "tail",
    });
    expect(messagesSearch({ partition: 1, offset: 12 }).partition).toBe(1);
    expect(messagesSearch({ partition: "1" }).partition).toBe(1);
    expect(messagesSearch({ record: "1:x" }).record).toBeUndefined();
    expect(topicsSearch({ internal: true, q: "ord" })).toMatchObject({ internal: true, q: "ord" });
    expect(topicsSearch({ internal: "no" }).internal).toBeUndefined();
    expect(whole("007")).toBe(7);
    expect(whole("1e3")).toBeUndefined();
  });

  test("the API query repeats a partition per value, as the server reads it", () => {
    expect(messagesQuery({ partition: "0,2", isolation: "read_committed", key: "a b" })).toBe("partition=0&partition=2&key=a+b&isolation=read_committed");
    expect(partitionsOf(undefined)).toEqual([]);
    expect(recordAt("3:9")).toEqual({ partition: 3, offset: 9 });
  });

  test("a From time reads as the server reads it: milliseconds, or a UTC date with an optional time", () => {
    expect(timeMs("1700000000000")).toBe(1_700_000_000_000);
    expect(timeMs("2026-11-13 14:30")).toBe(Date.UTC(2026, 10, 13, 14, 30));
    expect(timeMs("2026-11-13T14:30:05Z")).toBe(Date.UTC(2026, 10, 13, 14, 30, 5));
    expect(timeMs("2026-11-13")).toBe(Date.UTC(2026, 10, 13));
    for (const bad of ["", "yesterday", "2026-13-01", "2026-11-13 25:00", "1969-12-31"]) expect(timeMs(bad)).toBeNull();
  });

  test("a before cursor (the pages past 200 records) is pairs of partition:offset, or nothing", () => {
    expect(messagesSearch({ before: "0:60,1:880" }).before).toBe("0:60,1:880");
    for (const bad of ["0", "0:x", "0:1,", ":1", "0:-1", 5]) expect(messagesSearch({ before: bad }).before).toBeUndefined();
    expect(messagesQuery({ limit: 200, before: "0:60" })).toBe("limit=200&before=0%3A60");
  });
});

describe("the server's formatting, in TypeScript", () => {
  test("sizes, spans and times say what format.rs says", () => {
    expect(bytes(512)).toBe("512 B");
    expect(bytes(8_388_608)).toBe("8.0 MiB");
    expect(bytes(41_628_876)).toBe("39.7 MiB");
    expect(span(41)).toBe("41 s");
    expect(span(3 * 3600 + 5 * 60)).toBe("3 h 5 min");
    expect(span(-3)).toBe("0 s");
    expect(timeoutText(60_000)).toBe("60 s");
    expect(timeoutText(900_000)).toBe("15 min");
    const day = Date.UTC(2026, 10, 13, 14, 32, 7);
    expect(stamp(day, day + 1000)).toBe("14:32:07");
    expect(stamp(day, day + 86_400_000)).toBe("Nov 13 14:32");
  });
});
