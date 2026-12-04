// Typed search params without a schema library in the main bundle (zod stays in the lazily loaded gallery): each parser
// keeps a value only when it is one of the allowed ones, so a hand-edited address can never put an unknown state on screen.

export function oneOf<const T extends readonly string[]>(allowed: T, raw: unknown): T[number] | undefined {
  return typeof raw === "string" && (allowed as readonly string[]).includes(raw) ? (raw as T[number]) : undefined;
}

export function shortText(raw: unknown, most = 64): string | undefined {
  return typeof raw === "string" && raw.length > 0 && raw.length <= most ? raw : undefined;
}

export type ConnectSearch = { as?: "properties" | "environment" };
export function connectSearch(s: Record<string, unknown>): ConnectSearch {
  return { as: oneOf(["properties", "environment"] as const, s.as) };
}

export type GallerySearch = {
  tab?: "messages" | "partitions" | "config";
  density?: "comfortable" | "compact";
  rows?: 1000;
  record?: string;
};
export function gallerySearch(s: Record<string, unknown>): GallerySearch {
  return {
    tab: oneOf(["messages", "partitions", "config"] as const, s.tab),
    density: oneOf(["comfortable", "compact"] as const, s.density),
    rows: s.rows === 1000 || s.rows === "1000" ? 1000 : undefined,
    record: shortText(s.record),
  };
}

// Create topic, a topic's write overlays, the Config tab.
/** `name`: a name to start from (the Topics list's "Create <filter>"). */
/** `created`: the done state of a topic just made (its own address, so a reload never shows the form again). */
export type CreateSearch = { step?: "config" | "review"; name?: string; created?: string };
export function createSearch(s: Record<string, unknown>): CreateSearch {
  return { step: oneOf(["config", "review"] as const, s.step), name: shortText(s.name, 249), created: shortText(typeof s.created === "number" ? String(s.created) : s.created, 249) };
}

export type TopicWriteSearch = { dialog?: "produce" | "delete" | "add-partitions" | "delete-records"; partition?: number };
export function topicWriteSearch(s: Record<string, unknown>): TopicWriteSearch {
  const p = typeof s.partition === "number" ? s.partition : typeof s.partition === "string" && /^\d{1,6}$/.test(s.partition) ? Number(s.partition) : undefined;
  return { dialog: oneOf(["produce", "delete", "add-partitions", "delete-records"] as const, s.dialog), partition: p !== undefined && Number.isInteger(p) && p >= 0 && p < 1_000_000 ? p : undefined };
}

export type ConfigSearch = { q?: string; show?: "changed" | "compaction" | "segments"; edit?: string; reset?: string };
export function configSearch(s: Record<string, unknown>): ConfigSearch {
  return { q: shortText(s.q, 120), show: oneOf(["changed", "compaction", "segments"] as const, s.show), edit: shortText(s.edit, 120), reset: shortText(s.reset, 120) };
}

// Settings, Access, Lab. Each overlay is a search param (Back closes it; a deep link opens it).
export const DYNAMIC_KEYS = ["log.segment.bytes", "log.index.interval.bytes", "message.max.bytes", "log.retention.bytes", "log.retention.ms"] as const;
export type SettingsSearch = { edit?: (typeof DYNAMIC_KEYS)[number]; scope?: "this" };
export function settingsSearch(s: Record<string, unknown>): SettingsSearch {
  return { edit: oneOf(DYNAMIC_KEYS, s.edit), scope: oneOf(["this"] as const, s.scope) };
}

/** The Data page's dialogs: Empty a topic (`topic`), Empty all topics, Erase everything. */
export type DataSearch = { dialog?: "empty" | "empty-all" | "erase"; topic?: string };
export function dataSearch(s: Record<string, unknown>): DataSearch {
  return { dialog: oneOf(["empty", "empty-all", "erase"] as const, s.dialog), topic: shortText(s.topic, 249) };
}

export type AccessSearch = { acl?: "new"; delete?: string; quota?: "new"; unquota?: string; q?: string; kind?: string; perm?: "allow" | "deny"; state?: "secured" };
export function accessSearch(s: Record<string, unknown>): AccessSearch {
  return {
    acl: oneOf(["new"] as const, s.acl),
    delete: shortText(s.delete, 1200),
    quota: oneOf(["new"] as const, s.quota),
    unquota: shortText(s.unquota, 1200),
    q: shortText(s.q, 249),
    kind: oneOf(["topic", "group", "cluster", "transactional-id", "delegation-token", "user"] as const, s.kind),
    perm: oneOf(["allow", "deny"] as const, s.perm),
    state: oneOf(["secured"] as const, s.state),
  };
}

export const LAB_TABS = ["slow", "fail", "drop", "expire", "rebalance", "compact"] as const;
export type LabTab = (typeof LAB_TABS)[number];
// Rule numbers are numbers in the address (`?rule=12`): a string that looks like a number would be written as JSON (`"12"`).
// `recipe`: the recipe the New rehearsal dialog was filled from; `stop`: the Stop all dialog.
export type LabSearch = { new?: LabTab; rule?: number; remove?: number; recipe?: string; stop?: "all" };
export function labSearch(s: Record<string, unknown>): LabSearch {
  const id = (raw: unknown) => ((typeof raw === "string" || typeof raw === "number") && /^\d{1,9}$/.test(String(raw)) ? Number(raw) : undefined);
  const recipe = typeof s.recipe === "string" && /^[a-z][a-z-]{0,39}$/.test(s.recipe) ? s.recipe : undefined;
  return { new: oneOf(LAB_TABS, s.new), rule: id(s.rule), remove: id(s.remove), recipe, stop: oneOf(["all"] as const, s.stop) };
}
