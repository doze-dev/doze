// A command that is cut off, at every statement and at any moment: nobody gets in meanwhile, and the next run ends it.
import { check } from "./engine";
import type { Server } from "./postgres-server";

/** Only the first `$2` lines of the `$1`-th psql of a command run, and then the command is gone. */
const SHIM = `mkdir -p /tmp/cut; rm -f /tmp/cut/count /tmp/cut/was; real=$(command -v psql)
cat >/tmp/cut/psql <<END
#!/bin/sh
n=\\$((\\$(cat /tmp/cut/count 2>/dev/null || echo 0) + 1)); echo \\$n >/tmp/cut/count
[ \\$n = $1 ] || exec $real "\\$@"
head -n $2 >/tmp/cut/part; $real "\\$@" </tmp/cut/part; touch /tmp/cut/was; exit 3
END
chmod 755 /tmp/cut/psql`;

async function was(s: Server): Promise<boolean> {
  return (await s.shell("test -e /tmp/cut/was")).ok;
}

const LEFT = `select coalesce((select string_agg(rolname, ' ') from pg_roles where rolname !~ '^(pg_|postgres$|host$|doze_left_)'), '') ||
  coalesce((select string_agg(' db ' || datname, ' ') from pg_database where datname !~ '^(postgres|template.|host)$'), '')`;

/** gone, with a guest's table in host and, where it may, users of its own. */
async function make(s: Server): Promise<string> {
  const a = await s.run(s.setup, "gone");
  await s.as("host", "hostpw", "host", "grant connect, create on database host to gone");
  const b = await s.as("gone", "gonepw", "host", "create schema of_gone", "create table of_gone.t as select 1 as a");
  if (!s.makesUsers) return a.ok && b.ok ? "" : a.out + b.out;
  const c = await s.as("gone", "gonepw", "gone", "create role g1 login createrole password 'g1'", "grant connect on database gone to g1");
  const d = await s.as("g1", "g1", "gone", "create role g2 login password 'g2'");
  return a.ok && b.ok && c.ok && d.ok ? "" : a.out + b.out + c.out + d.out;
}

/** The second run, and what is there after it. */
async function ends(s: Server, at: string, wrong: string[]): Promise<void> {
  const r = await s.run(s.remove, "gone");
  const left = await s.root(LEFT);
  if (!r.ok || left) wrong.push(`${at}: ${r.out} left ${left}`);
  const kept = await s.as("host", "hostpw", "host", "select a from of_gone.t", "drop schema of_gone cascade");
  if (!kept.ok || kept.out !== "1") wrong.push(`${at}: host cannot use what was left: ${kept.out}`);
}

async function removals(s: Server): Promise<void> {
  const wrong: string[] = [];
  let points = 0;
  for (let call = 1, hit = true; hit && call < 40; call++) {
    hit = false;
    for (let lines = 0; lines < 12; lines++) {
      const m = await make(s);
      if (m) wrong.push(`making it: ${m}`);
      await s.shell(SHIM, String(call), String(lines));
      const cut = await s.run(s.remove, "gone", "/tmp/cut");
      const happened = await was(s);
      if (happened) points++;
      hit ||= happened;
      const left = await s.root(LEFT);
      if (happened && cut.ok && left) wrong.push(`psql ${call} line ${lines}: said it was done, with ${left}`);
      const in_ = await s.as("host", "hostpw", "gone", "select 1");
      if (in_.ok) wrong.push(`psql ${call} line ${lines}: host gets into gone`);
      await ends(s, `psql ${call} line ${lines}`, wrong);
      if (!happened) break;
    }
  }
  check(`a removal cut at ${points} points ends with the next`, points > 20 && !wrong.length, `${wrong.length}: ${wrong.slice(0, 4).join(" ; ")}`);
}

async function setups(s: Server): Promise<void> {
  const wrong: string[] = [];
  let points = 0;
  for (let lines = 0; lines < 60; lines++) {
    await s.shell(SHIM, "1", String(lines));
    const cut = await s.run(s.setup, "gone", "/tmp/cut");
    points++;
    const other = await s.as("host", "hostpw", "gone", "select 1");
    if (other.ok) wrong.push(`line ${lines}: host gets into gone`);
    const again = await s.run(s.setup, "gone");
    const own = await s.as("gone", "gonepw", "gone", "create table t (a int)", "select 1");
    if (!again.ok || own.out !== "1") wrong.push(`line ${lines}: ${again.out} ${own.out}`);
    const r = await s.run(s.remove, "gone");
    if (!r.ok) wrong.push(`line ${lines}: remove: ${r.out}`);
    if (cut.ok) wrong.push(`line ${lines}: said it was done`);
    if (lines > s.setup.split("\n").length) break;
  }
  check(`a setup cut at ${points} points ends with the next, and nobody else gets in`, !wrong.length, `${wrong.length}: ${wrong.slice(0, 4).join(" ; ")}`);
}

/** Killed at any moment, with everything it started. */
async function kills(s: Server): Promise<void> {
  const wrong: string[] = [];
  let killed = 0;
  for (let i = 0; i < 25; i++) {
    const m = await make(s);
    if (m) wrong.push(`making it: ${m}`);
    const after = (0.02 + i * 0.02).toFixed(2);
    const r = await s.shell(`export STACK=gone PASSWORD=gonepw; timeout -s KILL ${after} sh -c "$1"`, s.remove);
    if (!r.ok) killed++;
    await ends(s, `after ${after} s`, wrong);
  }
  check(`${killed} removals of 25 killed in the middle end with the next`, killed > 5 && !wrong.length, `${wrong.length}: ${wrong.slice(0, 4).join(" ; ")}`);
}

export async function cuts(s: Server): Promise<void> {
  await s.run(s.setup, "host");
  await removals(s);
  await setups(s);
  await kills(s);
  await s.run(s.remove, "host");
  const left = await s.root(LEFT);
  check("nothing is left of what was cut", !/gone|g1|g2/.test(left), left);
}
