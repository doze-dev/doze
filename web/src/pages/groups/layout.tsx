// One group (classic, KIP-848 or rebalancing, and the tabs under it): the name once as the h1 with
// its state and pills, the actions, the figures as a stat strip, the chips that switch group, the tabs as routes (Members,
// Lag, Story, Wire), and the group's write dialogs, each routed by `?dialog=`.
import { useIsFetching, useQueryClient } from "@tanstack/react-query";
import { getRouteApi, Link, Outlet, useLocation, useNavigate } from "@tanstack/react-router";
import { RadioIcon, RotateCcwIcon, Trash2Icon, UsersIcon } from "lucide-react";
import { ApiFailure } from "@/api/client";
import { groupKeys, useGroup } from "@/api/groups";
import type { GroupHead } from "@/api/types/GroupHead";
import type { GroupShareView } from "@/api/types/GroupShareView";
import { Combobox } from "@/components/app/combobox";
import { EmptyState } from "@/components/app/empty-state";
import { PageHeader } from "@/components/app/page-header";
import { RefreshControl } from "@/components/app/refresh-control";
import { type Stat, StatStrip } from "@/components/app/stat";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { number } from "@/lib/format";
import { cn } from "@/lib/utils";
import { PageError } from "../page-error";
import { GroupDialogs } from "./dialogs";
import { useRoutedOverlay } from "./overlay";
import { PhaseWord } from "./parts";
import { stamp } from "./words";

const route = getRouteApi("/groups/$group");

function pills(h: GroupHead): string[] {
  if (h.protocol === "consumer") return ["consumer protocol (KIP-848)", `epoch ${h.generation}`];
  if (h.protocol === "share") return ["share group (KIP-932)", `epoch ${h.generation}`];
  if (h.protocol === "streams") return ["streams group (KIP-1071)", `epoch ${h.generation}`];
  const out = ["classic"];
  if (h.assignor && h.phase !== "empty") out.push(h.assignor);
  out.push(h.phase === "empty" ? "no members" : h.phase === "rebalancing" ? `generation ${h.generation + 1} forming` : `generation ${h.generation}`);
  return out;
}

function stats(h: GroupHead, share: GroupShareView | null): Stat[] {
  // State and generation are the pills under the h1: said once.
  if (share) {
    // A share group commits nothing: what it holds and what it gave up on take the commits' places.
    const held = share.rows.reduce((n, r) => n + r.acquired, 0);
    const archived = share.rows.reduce((n, r) => n + r.archived, 0);
    return [
      { label: "Members", value: number(h.members.length), ch: 4 },
      { label: "Not done with", value: number(h.lag_total), unit: "records", ch: 9 },
      { label: "Held", value: number(held), unit: "records under a lock", ch: 9 },
      { label: "Archived", value: number(archived), unit: "never delivered again", ch: 9 },
    ];
  }
  return [
    { label: "Members", value: number(h.members.length), ch: 4 },
    { label: "Lag", value: number(h.lag_total), unit: "records behind", ch: 9 },
    { label: "Committed", value: number(h.commits), unit: h.commits === 1 ? "partition" : "partitions", ch: 4 },
    h.last_commit_ms !== null ? { label: "Last commit", value: stamp(h.last_commit_ms, h.now_ms), unit: "UTC", mono: true, ch: 11 } : { label: "Last commit", value: "never", mono: true, ch: 11 },
  ];
}

const TABS = [
  { to: "/groups/$group", label: "Members", tail: "", count: (h: GroupHead) => h.members.length },
  { to: "/groups/$group/lag", label: "Lag", tail: "/lag", count: (h: GroupHead) => h.lag_total },
  { to: "/groups/$group/story", label: "Story", tail: "/story", count: (h: GroupHead) => h.story.count },
  { to: "/groups/$group/wire", label: "Wire", tail: "/wire", count: undefined },
] as const;

/** Which tab the address is on (by the part after the group's segment). */
function useTab(): (typeof TABS)[number] {
  const path = useLocation({ select: (l) => l.pathname });
  return TABS.find((t) => t.tail && path.endsWith(t.tail)) ?? TABS[0];
}

function Switch({ h, tail }: { h: GroupHead; tail: string }) {
  const navigate = useNavigate();
  const to = `/groups/$group${tail}` as "/groups/$group";
  if (h.groups.length <= 8) {
    return (
      <div className="mb-6 flex flex-wrap items-center gap-2" data-testid="switch-group">
        <span className="mr-1 flex items-center gap-1.5 text-[13px] text-muted-foreground">
          <UsersIcon className="size-4" aria-hidden /> Switch group
        </span>
        {h.groups.map((g) =>
          g === h.id ? (
            <span key={g} aria-current="true" className="rounded-full border border-primary/30 bg-accent px-3.5 py-1 font-mono text-[12.5px] text-bright">
              {g}
            </span>
          ) : (
            <Link key={g} to={to} params={{ group: g }} className="rounded-full border bg-card px-3.5 py-1 font-mono text-[12.5px] text-foreground hover:border-primary/40 hover:text-link focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none">
              {g}
            </Link>
          ),
        )}
      </div>
    );
  }
  return (
    <div className="mb-6 flex items-center gap-3" data-testid="switch-group">
      <span className="flex items-center gap-1.5 text-[13px] text-muted-foreground">
        <UsersIcon className="size-4" aria-hidden /> Switch group
      </span>
      <Combobox options={h.groups.map((g) => ({ value: g, label: g }))} value={h.id} onChange={(g) => g && g !== h.id && void navigate({ to, params: { group: g } })} search="Search groups…" aria-label="Switch group" className="w-72 font-mono" />
    </div>
  );
}

function Tabs({ h }: { h: GroupHead }) {
  const on = useTab();
  return (
    <nav aria-label="Group" className="mb-8 flex gap-1 border-b" data-testid="group-tabs">
      {TABS.map((t) => {
        const here = t === on;
        return (
          <Link
            key={t.label}
            to={t.to}
            params={{ group: h.id }}
            aria-current={here ? "page" : undefined}
            className={cn(
              "-mb-px flex items-center gap-2 border-b-2 px-3 pb-2.5 text-[14.5px] focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
              here ? "border-primary font-medium text-bright" : "border-transparent text-muted-foreground hover:text-foreground",
            )}
          >
            {t.label}
            {/* A count of reserved width: a count that grows (Lag 14, 292, 477) never moves the tabs after it. */}
            {t.count && <span className="inline-block min-w-[6ch] rounded-md bg-well px-1.5 text-center font-mono text-[11.5px] text-muted-foreground tabular-nums">{number(t.count(h))}</span>}
          </Link>
        );
      })}
    </nav>
  );
}

export function NoGroup({ id, message }: { id: string; message: string }) {
  return (
    <>
      <PageHeader title="No such group" crumbs={[{ label: "Groups", to: "/groups" }]} />
      <EmptyState
        icon={UsersIcon}
        title={id}
        action={
          <Button asChild>
            <Link to="/groups">Back to Groups</Link>
          </Button>
        }
      >
        {message}
      </EmptyState>
    </>
  );
}

export function GroupLayout() {
  const { group: id } = route.useParams();
  const search = route.useSearch();
  const res = useGroup(id);
  const overlay = useRoutedOverlay("dialog");
  const qc = useQueryClient();
  const fetching = useIsFetching({ queryKey: groupKeys.group(id) }) > 0;
  const tab = useTab();
  const openDialog = (dialog: "reset" | "delete" | "delete-offsets", from: HTMLElement) => overlay.open(dialog, from);
  if (res.isError && !res.data) {
    if (res.error instanceof ApiFailure && res.error.status === 404) return <NoGroup id={id} message={res.error.message} />;
    return <PageError error={res.error} onRetry={() => void res.refetch()} />;
  }
  const h = res.data?.head;
  // The topics the group reads (those that still exist): what "Tail this group's input" follows.
  const input = (res.data?.topics ?? []).filter((t) => t.exists).map((t) => t.name).slice(0, 32);
  const refresh = <RefreshControl updatedAt={res.dataUpdatedAt} fetching={fetching} onRefresh={() => {
        void qc.invalidateQueries({ queryKey: groupKeys.group(id) });
        void qc.invalidateQueries({ queryKey: ["live-group-wire", id] });
      }} />;
  return (
    <>
      <PageHeader
        title={id}
        mono
        crumbs={[{ label: "Groups", to: "/groups" }]}
        refresh={refresh}
        sub={
          h ? (
            <span className="flex flex-wrap items-center gap-2" data-testid="group-pills">
              <PhaseWord phase={h.phase} />
              {pills(h).map((p) => (
                <Badge key={p} variant="outline" className="rounded-full bg-card font-normal text-muted-foreground">
                  {p}
                </Badge>
              ))}
            </span>
          ) : (
            <Skeleton className="h-6 w-72" />
          )
        }
        actions={
          <>
            {input.length > 0 && (
              <Button variant="outline" className="bg-card" asChild>
                <Link to="/tail" search={{ topic: input }} title={`Follow ${input.join(", ")} on the Live tail page`} data-testid="tail-input">
                  <RadioIcon /> Tail this group's input
                </Link>
              </Button>
            )}
            {/* A share group commits no offset: its starts are moved with kafka-share-groups (the Lag tab says how). */}
            {h?.protocol !== "share" && (
              <>
                <Button variant="outline" className="bg-card" onClick={(e) => openDialog("reset", e.currentTarget)} data-testid="open-reset">
                  <RotateCcwIcon /> Reset offsets
                </Button>
                <Button variant="outline" className="bg-card" onClick={(e) => openDialog("delete-offsets", e.currentTarget)} data-testid="open-delete-offsets">
                  <Trash2Icon /> Delete offsets
                </Button>
              </>
            )}
            <Button variant="outline" className="border-bad/40 bg-card text-bad hover:bg-bad/5 hover:text-bad" onClick={(e) => openDialog("delete", e.currentTarget)} data-testid="open-delete">
              <Trash2Icon /> Delete group
            </Button>
          </>
        }
      />
      {h ? (
        <>
          <StatStrip stats={stats(h, res.data?.share ?? null)} className="mb-6" />
          <Switch h={h} tail={tab.tail} />
          <Tabs h={h} />
          <Outlet />
          <GroupDialogs id={id} head={h} dialog={search.dialog} onClose={overlay.close} />
        </>
      ) : (
        <div className="flex flex-col gap-4" aria-busy>
          <Skeleton className="h-[106px] rounded-xl" />
          <Skeleton className="h-9 w-96 rounded-full" />
          <Skeleton className="h-80 rounded-xl" />
        </div>
      )}
    </>
  );
}
