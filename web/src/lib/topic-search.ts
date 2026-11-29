// The typed search params of the Topics pages: every filter is in the address, so Back, a reload and a shared
// link all show the same page. Parsed by hand like `search.ts` (no schema library in the main chunk): a value that is not one
// of the allowed ones is dropped, never shown.
import { shortText } from "./search";

/** A whole number from 0 (the router hands numbers over parsed, a hand-edited address hands text). */
export function whole(raw: unknown): number | undefined {
  const n = typeof raw === "number" ? raw : typeof raw === "string" && /^\d{1,15}$/.test(raw.trim()) ? Number(raw.trim()) : NaN;
  return Number.isSafeInteger(n) && n >= 0 ? n : undefined;
}

/** `dialog` and `name` are for the Create topic page, with a name to start from). */
export type TopicsSearch = { q?: string; internal?: true; dialog?: string; name?: string };
export function topicsSearch(s: Record<string, unknown>): TopicsSearch {
  return { dialog: shortText(s.dialog, 32), name: shortText(s.name, 249), q: shortText(typeof s.q === "number" ? String(s.q) : s.q, 249), internal: s.internal === true || s.internal === 1 || s.internal === "1" || s.internal === "true" ? true : undefined };
}

/** The overlays of a topic's pages (`writes/overlays.tsx` mounts them): `?dialog=produce`. */
export type TopicSearch = { dialog?: string };
export function topicSearch(s: Record<string, unknown>): TopicSearch {
  return { dialog: shortText(s.dialog, 32) };
}

export type Isolation = "read_uncommitted" | "read_committed";

export type MessagesSearch = TopicSearch & {
  /** `0` or `0,2`: the partitions read; none is all. One is a number, so the address says `partition=1` (a text that reads
   * as a number would be written quoted). */
  partition?: number | string;
  offset?: number;
  /** As typed: `2026-11-13 14:30` (UTC) or milliseconds. */
  time?: string;
  key?: string;
  isolation?: "read_committed";
  limit?: number;
  /** Records older than these, partition by partition (`0:1200,1:880`): the pages past 200 records. */
  before?: string;
  /** The record Sheet: `partition:offset`. */
  record?: string;
  /** The Live tail. */
  mode?: "tail";
};

export function partitionsOf(raw: string | number | undefined): number[] {
  if (raw === undefined || raw === "") return [];
  const out = new Set<number>();
  for (const p of String(raw).split(",")) {
    const n = whole(p);
    if (n !== undefined && n <= 1_000_000) out.add(n);
  }
  return [...out].sort((a, b) => a - b);
}

export function messagesSearch(s: Record<string, unknown>): MessagesSearch {
  const parts = partitionsOf(typeof s.partition === "number" || typeof s.partition === "string" ? s.partition : undefined);
  const record = typeof s.record === "string" && /^\d{1,9}:\d{1,18}$/.test(s.record) ? s.record : undefined;
  const limit = whole(s.limit);
  return {
    ...topicSearch(s),
    partition: partitionParam(parts),
    offset: whole(s.offset),
    time: shortText(typeof s.time === "number" ? String(s.time) : s.time, 40),
    key: shortText(typeof s.key === "number" ? String(s.key) : s.key, 512),
    isolation: s.isolation === "read_committed" ? "read_committed" : undefined,
    limit: limit && limit > 0 && limit <= 200 ? limit : undefined,
    before: typeof s.before === "string" && /^\d{1,9}:\d{1,18}(,\d{1,9}:\d{1,18}){0,255}$/.test(s.before) ? s.before : undefined,
    record,
    mode: s.mode === "tail" ? "tail" : undefined,
  };
}

/** The address's form of a set of partitions: none, one (a number) or several (`0,2`). */
export function partitionParam(parts: (number | string)[]): number | string | undefined {
  if (parts.length === 0) return undefined;
  return parts.length === 1 ? Number(parts[0]) : parts.join(",");
}

/** The API's query for a Messages search (`partition=0&partition=2&isolation=read_committed`). */
export function messagesQuery(s: MessagesSearch): string {
  const q = new URLSearchParams();
  for (const p of partitionsOf(s.partition)) q.append("partition", String(p));
  if (s.offset !== undefined) q.set("offset", String(s.offset));
  if (s.time) q.set("time", s.time);
  if (s.key) q.set("key", s.key);
  if (s.isolation) q.set("isolation", s.isolation);
  if (s.limit) q.set("limit", String(s.limit));
  if (s.before) q.set("before", s.before);
  return q.toString();
}

/** `1:16050` as a place. */
export function recordAt(raw: string | undefined): { partition: number; offset: number } | null {
  if (!raw) return null;
  const [p, o] = raw.split(":");
  const partition = whole(p);
  const offset = whole(o);
  return partition === undefined || offset === undefined ? null : { partition, offset };
}

export type PartitionSearch = TopicSearch & { partition?: number };
export function partitionSearch(s: Record<string, unknown>): PartitionSearch {
  const p = whole(s.partition);
  return { ...topicSearch(s), partition: p };
}

/** A From time as the server reads it (format/read.rs parse_time): milliseconds, or a UTC `YYYY-MM-DD[ HH:MM[:SS]]`. */
export function timeMs(text: string): number | null {
  const t = text.trim().replace(/Z$/, "");
  if (/^\d{1,15}$/.test(t)) return Number(t);
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{2}):(\d{2})(?::(\d{2}))?)?$/.exec(t);
  if (!m) return null;
  const [y, mo, d, h, mi, se] = [m[1], m[2], m[3], m[4] ?? "0", m[5] ?? "0", m[6] ?? "0"].map(Number) as [number, number, number, number, number, number];
  if (y < 1970 || mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59 || se > 59) return null;
  return Date.UTC(y, mo - 1, d, h, mi, se);
}
