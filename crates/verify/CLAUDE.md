# openarchistudio-verify

`cargo verify`: the checks of a change, run as fast as the machine does them without running out of memory. A tool for
developing, which nothing ships and no crate depends on. How to call it is in [AGENTS.md](../../AGENTS.md#fast-builds-and-tests).

- `main.rs`: the parts, what a changed file reaches (`reached`), the builds in their order and what is said of them. A new crate
  whose change reaches other parts than its folder's rule says adds a line to `reached`.
  [The core's tests from outside](../core-tests/CLAUDE.md), the test modules inside it and [test support](../test-support/CLAUDE.md)
  select the core's tests, lint and formatting. Changes to modules that also contain application code keep the wider checks.
- `guard.rs`: a program and all it starts held to a memory limit. It starts once the limit and what the others may still take fit
  in the free memory with `RESERVE` left over. On a busy machine a single check may start with 4096 MB above the reserve
  and fewer Cargo jobs. With 12500 MB above it a build runs all its threads. A cold core test build or a retry waits for 10600 MB above the reserve on a 32 GB workstation.
  The threshold scales down on smaller machines. The last Cargo log, the existence of its test executable and changes
  to the build profiles, manifests and lockfile guide this scheduling decision. Cargo still checks all inputs.
  The guard stops a program past its
  limit or when free memory drops below the reserve. It watches and
  stops, five times a second, since a hard limit takes system calls and so `unsafe`, which the workspace forbids.
  `cargo verify within 5000 PROGRAM ARGUMENTS...` puts any other program under it, an import of a large project for one.
- `shards.rs`: one test at a time in each process. The property campaigns, sweeps and drawing tests also share out their
  own work. `workers` counts those threads against the same budget via `P_THREADS` and `RAYON_NUM_THREADS`. Timings in
  `target/verify/<part>.times.json` put the longest tests first. Without `all` or a name, the core's tests that took more
  than a minute (`LONG`) when they last passed are left out and counted. One that never ended is run again. A filter selects tests before the runner copies any binaries.

## What keeps a build short

The core is one crate of 288,000 lines and most of any build. The compiler reads it on one processor, so what helps is to build it
less often:

- **One build of the core for all.** The command line, the window and the tests from outside take the same settings
  (`ci/fast-build.toml`, `ci/local-tests.toml`) and the same selection of packages, `--workspace` as `cargo test` sees it: Cargo
  gives each selection its own features of the shared libraries, down to those of a build script, and each set of features its own
  core. Keep the public lookup test in `crates/i18n/tests/lookup.rs`. It brings the catalog tests' `syn` and `proc-macro2`
  into the target graph for integration builds too. Otherwise Cargo builds `unicode-ident` only for the host there,
  changing the fingerprints of the derive macros, Serde and the entire core. `cargo verify` reports a duplicate build.
  `RUSTC_BOOTSTRAP=1 cargo test ... -Z unstable-options --unit-graph` shows a build's plan without building: compare two for the
  library whose features or profile differ. Check the actual Cargo logs as well. Two plans can list identical features and
  still use different artifacts when a build dependency is also used by a target.
- **Local binaries.** `cargo verify build` builds the desktop and CLI in `target/debug` with the test source identity.
  Specify `desktop` or `cli` to build one. Selecting `--test lookup` alongside the binaries keeps the shared graph and
  costs only a small test executable. No tests run. `cargo verify integration` also leaves the CLI there.
- **Incremental, always.** `CARGO_INCREMENTAL` on and off are two builds.
- **Keep the core's unit tests in small compilation units.** `cargo verify core` and `cargo core-test` both add
  `ci/core-tests.toml`. Its 4096 is an upper bound on the number of pieces rustc can cache. Cargo's job count limits
  concurrent work. The core library for the applications and integration tests keeps its existing profile.
  Replaying the four test-file edits of `08baea95f` on Windows regenerated 26 of 1527 object files, down from 180 of 256.
  The rebuild took 155 s with a peak of 8821 MB. The old 855 s included a restart under memory pressure. Machine load
  differed between runs. The first build of the new cache took 473 s with eight jobs and dependencies already built,
  and 258 s with twelve at 12987 MB.
- **Keep test workers and model-independent inputs separate.** Only the core's tests, inside and outside, depend on `openarchistudio-test-support`.
  Build it at optimisation level 2 to avoid sharing its generic instances with the core. Replaying the switch from scoped
  threads to Rayon and parallel plan drawing now touches the worker and tower test. On the same Windows machine this
  regenerated 4 of 1529 objects in 90 s at 6727 MB peak. The test binary went from 171.3 to 170.3 MB. A first split at
  level 0 regenerated 947 objects in 197 s. Parsing literal cases once also brought the support build at level 2 from
  118 s to 2 s. These are build times with dependencies cached. Test execution and other workloads vary independently.
- **No whole-program pass** (`lto = "off"`). An optimised build otherwise ends in "thin local" LTO, which every changed line starts over:
  287 s for the core's tests after one line, 111 s without, for tests a tenth slower. To see where a build's time goes, run the
  compiler's own call (`cargo ... -vv` prints it) again with `RUSTC_BOOTSTRAP=1` and `-Ztime-passes`.
- **Few test programs.** Each one holds the whole core and is linked again after any change: one for a crate.
- **The core knows nothing of the library reader**, not even in its tests, so a change of the reader builds the reader and what
  shows its work.
- **Outside crates are optimised.** They are built once; the window's tests spend most of their time in them.
- **The usual priority.** Windows keeps a program that runs behind the others to a processor's slow cores, where the compiler, on
  one core most of the time, takes twice as long. What the machine's user needs is left free by the number of threads instead.

A long test is as long as its slowest thread: cases that don't need each other run at once (`at_once` in [test support](../test-support/CLAUDE.md)), and what a
test repeats for a model nothing changed it does once. In tests a session holds the check of what a command changed to the check
of the whole model, for its first 200 commands and then for one of sixteen (`Session::held_to_whole`).
