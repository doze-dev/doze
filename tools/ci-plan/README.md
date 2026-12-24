# ci-plan: what CI runs for a change

CI does not run every job for every change. The `plan` job in `.github/workflows/ci.yml` reads what the change
touches and runs the jobs that change can reach. The job's summary shows a table of every job and why it runs or not.

```sh
bun tools/ci-plan/plan.ts                     # what CI will run for this branch (against origin/main)
bun tools/ci-plan/plan.ts --base A --head B   # between two commits
bun tools/ci-plan/plan.ts --mac-checks        # what `cargo xtask mac-check` runs for it, in words
bun tools/ci-plan/replay.ts 60                # what it would have run for the last 60 merged pull requests
bun tools/ci-plan/guard.ts                    # the assumptions below, checked against the code
bun test tools/ci-plan                        # the rules' tests
```

## How a change becomes a plan

1. **Files to crates.** A file inside a crate's folder changes that crate. `rules.ts` places everything else:
   - `EXTRA`: files outside a crate that crates read, such as `tools/module-oracle` (the modules' goldens),
     `apps/doze-app/src` (a doze-desk test scans it) or `.githooks` (an xtask test runs the hooks' shell test);
   - `SCOPED`: a job's own script or command, such as `.github/ci/check.sh` or `xtask/src/weight.rs`; that job runs over
     every crate;
   - `EVERYTHING`: `ci.yml`, the toolchain, lints, vendored crates, the planner itself;
   - `INERT`: docs, notes, tools CI never runs, and the machine scripts in `scripts/`.

   **A file no rule places runs everything**, so a new top-level folder is never silently skipped.
2. **Crates to affected crates.** A source change reaches every crate that depends on it, through the graph in
   `Cargo.lock` (normal, dev and build edges, every target). A change only to what a crate's own tests compile reaches
   that crate alone: `tests/`, `benches/`, `examples/`, `testdata/`, a `#[cfg(test)]` `tests.rs` or `tests/`, or its
   notes.
   - `Cargo.lock`: the third-party packages that changed reach the crates that use them.
   - The root `Cargo.toml`: each release profile reaches what is built in it (`release-app` macos-app, `release-doze`
     weight-doze, `release`, which both inherit, both); anything else (members, lints, patches,
     `[workspace.dependencies]`) runs everything.
   - The diff is taken with `--no-renames`: a moved file counts at its old path too, so the old path's readers run.
3. **Affected crates to jobs:**

   | Job | Runs when |
   |---|---|
   | check, windows; macos-check | any crate is affected; they lint and test those crates |
   | os; macos-os | one of `os.sh`'s packages is affected; only those run |
   | modules; macos-modules | a module, doze-names or doze-hcl is affected; only those modules, and only their engines are downloaded |
   | macos-app | doze-app is affected, or a release profile it is built in changed |
   | weight-doze | something doze is *built* from changed (normal and build dependencies only: a test change never reaches a binary) |
   | supply-chain | `Cargo.lock`, a `Cargo.toml` or `deny.toml` changed |
   | fuzz | a fuzzed crate, or a crate its fuzz manifest names, is affected; its targets, found on disk |

   **The `macos-*` names are not CI jobs.** CI has no macOS job for any event (owner 2026-12-24). They are the parts of
   `cargo xtask mac-check` (`MAC_CHECKS` in `decide.ts`), planned by the same rules into the plan's `mac`, apart from
   its `jobs`, so `all-green` never looks for them. `plan.ts --mac-checks` prints them as words, a line each:
   `macos-app` is a part whole, `macos-check:doze-cli` a part for one crate (`macos-os`: for one package,
   `macos-modules`: for one module). mac-check runs those words and stamps the ones that passed, and
   `.githooks/pre-push` wants every one of them in the stamp. `docs/port/ci-health.md`, "macOS", has the rest.

   A change only inside a fuzz folder runs that fuzzing and `check` with no crate (its lint-size and fuzz-check read fuzz
   targets). kafka's and aws's jobs left with them for doze-broker and doze-cloud, and the containers engine's for
   doze-containers (2026-12); each of those repositories has a planner of its own.

## What keeps it honest

- **`guard.ts`**, which `check.sh` runs on every change (and `.githooks/pre-commit` before a commit, for those who
  opted in with `just hooks`), fails CI when:
  - a `tests.rs` or `tests/` module is not behind exactly `#[cfg(test)]` or `#[cfg(all(test, …))]` (a
    `cfg(feature = "test-support")` module reaches other crates, so the test-only rule would be unsound);
  - a crate reads a path outside its folder that no rule ties back to it (a change there would skip that crate);
  - a core crate depends on a kafka, aws or containers-engine crate (should one come back), or one of those depends on
    core outside the SDK list (`SDK` in guard.ts): the boundary the repository split (2026-12) cut along. Those
    crates live in doze-broker, doze-cloud and doze-containers now, so here this check guards against a way back.
- **The tests** pin each rule with a small made-up workspace.
- **The nightly run** (02:00 in India, on main; no macOS) runs every job over every crate, fuzzes every target for a
  minute and checks today's advisories. It finds what a planned run can miss: an edge no rule knows, a new advisory, a fuzz crash.
  - When it is red it opens an issue, "Nightly CI is red"; that issue closes itself on the next green night.
  - It is also the only run that saves the build caches. Every pull request and merge group restores main's, instead of
    building from nothing and saving caches no later run can read.
- **`all-green`**, the check main requires, fails if any job the plan wanted did not pass, or if a job ran that the plan
  skipped.

## Adding things

- **A new crate:** nothing to do. The graph comes from `Cargo.lock`.
- **A crate that reads a file outside its folder:** add an `EXTRA` line. The guard tells you which.
- **A new fuzz target:** nothing to do. `fuzz.sh` finds targets on disk; give unusual input sizes a line in its `flags`.
- **A new CI job:** give it a rule in `decide.ts` (and a name in `JOBS`), a `run_<job>` output in `plan.ts`, an `if:` on it in `ci.yml`, and
  add it to `all-green`'s `needs`.
