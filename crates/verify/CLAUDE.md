# openarchistudio-verify

`cargo verify`: the checks of a change, run as fast as the machine does them without running out of memory. A tool for
developing, which nothing ships and no crate depends on. How to call it is in [AGENTS.md](../../AGENTS.md#fast-builds-and-tests).

- `main.rs`: the parts, what a changed file reaches (`reached`), the builds in their order and what is said of them. A new crate
  whose change reaches other parts than its folder's rule says adds a line to `reached`.
- `guard.rs`: a program and all it starts held to a memory limit. It starts once the limit and what the others may still take fit
  in the free memory with `RESERVE` left over, and is stopped past its limit or when the machine runs short. It watches and
  stops, five times a second, since a hard limit takes system calls and so `unsafe`, which the workspace forbids.
  `cargo verify within 5000 PROGRAM ARGUMENTS...` puts any other program under it, an import of a large project for one.
- `shards.rs`: a test program's tests in many processes, one thread each. How long each test took is kept in
  `target/verify/<part>.times.json`, so the longest start first and all processes end together.

## What keeps a build short

The core is one crate of 288,000 lines and most of any build. The compiler reads it on one processor, so what helps is to build it
less often:

- **One build of the core for all.** The command line, the window and the tests from outside take the same settings
  (`ci/fast-build.toml`, `ci/local-tests.toml`) and the same selection of packages, `--workspace` as `cargo test` sees it: Cargo
  gives each selection its own features of the shared libraries, down to those of a build script, and each set of features its own
  core. A dev-dependency of the core that turns on a feature no other crate has would split it again; such a test goes to the
  command line's. `cargo verify` says when a run built the core twice.
  `RUSTC_BOOTSTRAP=1 cargo test ... -Z unstable-options --unit-graph` shows a build's plan without building: compare two for the
  library whose features or profile differ.
- **The command line comes with the integration tests.** `cargo verify integration` leaves it in `target/debug`; `cargo build` would
  make another core, for its selection has no features of tests.
- **Incremental, always.** `CARGO_INCREMENTAL` on and off are two builds.
- **No whole-program pass** (`lto = "off"`). An optimised build otherwise ends in "thin local" LTO, which every changed line starts over:
  287 s for the core's tests after one line, 111 s without, for tests a tenth slower. To see where a build's time goes, run the
  compiler's own call (`cargo ... -vv` prints it) again with `RUSTC_BOOTSTRAP=1` and `-Ztime-passes`.
- **Few test programs.** Each one holds the whole core and is linked again after any change: one for a crate.
- **The core knows nothing of the library reader**, not even in its tests, so a change of the reader builds the reader and what
  shows its work.
- **Outside crates are optimised.** They are built once; the window's tests spend most of their time in them.
- **The usual priority.** Windows keeps a program that runs behind the others to a processor's slow cores, where the compiler, on
  one core most of the time, takes twice as long. What the machine's user needs is left free by the number of threads instead.

A long test is as long as its slowest thread: cases that don't need each other run at once (`oracle_tests::at_once`), and what a
test repeats for a model nothing changed it does once. In tests a session holds the check of what a command changed to the check
of the whole model, for its first 200 commands and then for one of sixteen (`Session::held_to_whole`).
