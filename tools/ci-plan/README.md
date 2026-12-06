# ci-plan: what CI runs for a change

CI does not run the same 27 jobs for every change. The `plan` job in `.github/workflows/ci.yml` reads what the change
touches and runs the jobs that change can reach. The job's summary shows a table of every job and why it runs or not.

```sh
bun tools/ci-plan/plan.ts                     # what CI will run for this branch (against origin/main)
bun tools/ci-plan/plan.ts --base A --head B   # between two commits
bun tools/ci-plan/replay.ts 60                # what it would have run for the last 60 merged pull requests
bun tools/ci-plan/guard.ts                    # the assumptions below, checked against the code
bun test tools/ci-plan                        # the rules' tests
```

## How a change becomes a plan

1. **Files to crates.** A file inside a crate's folder changes that crate. `rules.ts` places everything else:
   - `EXTRA`: files outside a crate that crates read, such as `web/` (kafka-console's bundle), `tools/module-oracle`
     (the modules' goldens) or `apps/doze-app/src` (a doze-desk test scans it);
   - `SCOPED`: a job's own script or command, such as `.github/ci/check.sh` or `xtask/src/weight.rs`; that job runs over
     every crate;
   - `EVERYTHING`: `ci.yml`, the toolchain, lints, vendored crates, the planner itself;
   - `INERT`: docs, notes, tools CI never runs.

   **A file no rule places runs everything**, so a new top-level folder is never silently skipped.
2. **Crates to affected crates.** A source change reaches every crate that depends on it, through the graph in
   `Cargo.lock` (normal, dev and build edges, every target). A change only to what a crate's own tests compile reaches
   that crate alone: `tests/`, `benches/`, `examples/`, `testdata/`, a `#[cfg(test)]` `tests.rs`, or its notes.
   - `Cargo.lock`: the third-party packages that changed reach the crates that use them.
   - The root `Cargo.toml`: dependency entries reach their users; release profiles reach the weight jobs; anything else
     runs everything.
3. **Affected crates to jobs:**

   | Job | Runs when |
   |---|---|
   | check, macos-check, windows | any crate is affected; they lint and test those crates |
   | os, macos-os | one of `os.sh`'s packages is affected; only those run |
   | modules, macos-modules | a module, doze-names, doze-hcl, doze-kafka or doze-aws is affected; only those modules, and only their engines are downloaded |
   | windows-kafka | one group's crates are affected; only that group |
   | macos-app | doze-app is affected |
   | weight-kafka, weight-aws, weight-doze | something the binary is *built* from changed (normal and build dependencies only: a test change never reaches a binary) |
   | web / console-check | `web/` or `console/` (or their committed bundles) changed |
   | console-e2e | `console/` or an aws crate changed; a core crate that reaches doze-aws only through its dependencies is covered by doze-aws's own tests |
   | supply-chain | `Cargo.lock`, a `Cargo.toml` or `deny.toml` changed |
   | fuzz | a fuzzed crate is affected; its targets, found on disk |

## What keeps it honest

- **`guard.ts`**, which `check.sh` runs on every change, fails CI when:
  - a `tests.rs` module is not behind `#[cfg(test)]` (the test-only rule would be unsound);
  - a crate reads a path outside its folder that no rule ties back to it (a change there would skip that crate);
  - a core crate depends on a kafka or aws crate, or one of those depends on core outside the SDK list (`SDK` in
    guard.ts): the boundary the repository split (2026-12) cuts along.
- **The tests** pin each rule with a small made-up workspace.
- **The nightly run** (02:00 in India, on main) runs every job over every crate, fuzzes every target for a minute and
  checks today's advisories. It finds what a planned run can miss: an edge no rule knows, a new advisory, a fuzz crash.
  - When it is red it opens an issue, "Nightly CI is red"; that issue closes itself on the next green night.
  - It is also the only run that saves the build caches. Every pull request and merge group restores main's, instead of
    building from nothing and saving caches no later run can read.
- **`all-green`**, the check main requires, fails if any job the plan wanted did not pass, or if a job ran that the plan
  skipped.

## Adding things

- **A new crate:** nothing to do. The graph comes from `Cargo.lock`.
- **A crate that reads a file outside its folder:** add an `EXTRA` line. The guard tells you which.
- **A new fuzz target:** nothing to do. `fuzz.sh` finds targets on disk; give unusual input sizes a line in its `flags`.
- **A new CI job:** give it a rule in `decide.ts`, a `run_<job>` output in `plan.ts`, an `if:` on it in `ci.yml`, and
  add it to `all-green`'s `needs`.
