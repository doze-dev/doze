// What the shared-containers proof (shared.ts) expects, with nothing run: which rows each project wrote, what an answer
// must hold, and the random order of the steps. A row's id starts with its project's name, so another project's row is
// known by sight.

/** What one project wrote into its own database. */
export class Written {
  /** Acknowledged: each must be there. */
  readonly sure = new Set<string>();
  /** Sent, and the answer was lost or was an error: each may be there. */
  readonly maybe = new Set<string>();
  /** How often its migration, and the task behind it, have run in the data that is there now. */
  runs = 1;
  private n = 0;

  constructor(readonly project: string) {}

  /** The id of its next row. No id is ever used twice, a reset included, so old data that comes back shows. */
  next(): string {
    this.n += 1;
    return `${this.project}-${this.n}`;
  }

  /** Its ids go on where the ones of `other` ended: the project has two sets of data, and no row is in both. */
  after(other: Written): void {
    this.n = Math.max(this.n, other.n);
  }

  /** The number of its last row. */
  get last(): number {
    return this.n;
  }

  /** Its data was deleted: nothing written before may be there again. When it wrote on meanwhile, `from` is the last row
   * before the deletion was asked for: what was written after that is there or is not, as it came before or after. */
  emptied(from = this.n): void {
    const later = [...this.sure, ...this.maybe].filter((id) => Number(id.split("-").pop()) > from);
    this.sure.clear();
    this.maybe.clear();
    for (const id of later) this.maybe.add(id);
    this.runs = 1;
  }

  /** What is wrong with `rows`, one line each; none: it is exactly what was written. */
  judge(rows: string[], runs: number, seeds: number): string[] {
    const wrong: string[] = [];
    const seen = new Set<string>();
    for (const id of rows) {
      if (seen.has(id)) wrong.push(`${id} is there twice`);
      seen.add(id);
      if (!id.startsWith(`${this.project}-`)) wrong.push(`${id} is ANOTHER PROJECT'S`);
      else if (!this.sure.has(id) && !this.maybe.has(id)) wrong.push(`${id} was deleted, or never written, and is there`);
    }
    for (const id of this.sure) if (!seen.has(id)) wrong.push(`${id} was written and is LOST`);
    if (runs !== this.runs) wrong.push(`its migration ran ${runs} times in this data, not ${this.runs}`);
    if (seeds !== this.runs) wrong.push(`the task behind its migration ran ${seeds} times in this data, not ${this.runs}`);
    if (wrong.length === 0) {
      // Now it is known what became of them.
      for (const id of this.maybe) if (seen.has(id)) this.sure.add(id);
      this.maybe.clear();
    }
    return wrong.map((w) => `${this.project}: ${w}`);
  }
}

/** Numbers from a seed (mulberry32): the same seed, the same run. */
export function random(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** `count` of `names`, in the order `next` gives, each as likely as another. */
export function order(names: string[], count: number, next: () => number): string[] {
  return Array.from({ length: count }, () => names[Math.floor(next() * names.length)] as string);
}

export type Args = {
  doze: string;
  /** An older release build of doze, for the steps that upgrade; empty: they are left out. */
  old: string;
  /** A doze-app that can draw off the screen; empty when there is none. */
  app: string;
  set: string;
  images: string;
  random: number;
  seed: number;
  only: string[];
  keep: boolean;
  /** Write down who asks a daemon to stop. */
  signals: boolean;
};

/** The command line, or what is wrong with it. */
export function parse(argv: string[], env: { seed: number }): Args | string {
  const a: Args = { doze: "", old: "", app: "", set: "", images: "", random: 0, seed: env.seed, only: [], keep: false, signals: false };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i] as string;
    if (flag === "--keep" || flag === "--signals") {
      a[flag === "--keep" ? "keep" : "signals"] = true;
      continue;
    }
    const value = argv[++i];
    if (value === undefined) return `${flag} takes a value`;
    if (flag === "--doze") a.doze = value;
    else if (flag === "--old") a.old = value;
    else if (flag === "--app") a.app = value;
    else if (flag === "--set") a.set = value;
    else if (flag === "--images") a.images = value;
    else if (flag === "--only") a.only = value.split(",");
    else if (flag === "--random" || flag === "--seed") {
      const n = Number(value);
      if (!Number.isInteger(n) || n < 0) return `${flag} takes a whole number, not ${value}`;
      if (flag === "--random") a.random = n;
      else a.seed = n;
    } else return `unknown argument ${flag}`;
  }
  if (!a.doze || !a.set) return "--doze and --set are needed";
  return a;
}
