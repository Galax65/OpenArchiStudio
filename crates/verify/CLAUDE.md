# openarchistudio-verify

`cargo verify`: the checks of a change, as fast as the machine does them while its user works on it. A tool for developing, which
nothing ships and no crate depends on. How to call it is in [AGENTS.md](../../AGENTS.md#fast-builds-and-tests); why the core is cut as
it is, with the measurements, in [the build's architecture](../../docs/build-architecture.md).

Initialize the [BIMCraft submodule](../../docs/bimcraft.md) before running Cargo. A change to `.gitmodules`,
the `upstream/BIMCraft` gitlink or files under that path selects both geometry and formats and their dependents.
Run upstream tests separately when working on BIMCraft itself.

- `main.rs`: the command line made into a `Plan` (`plan`), its builds in their order, each one's tests beside the next build, and what is
  said of them. The changed crates' own tests go first, where they are few (`NEAR`). Each word that names tests has to find one, or the
  run fails.
- `turn.rs`: one heavy run at a time on a machine, whatever checkout or session it is of, `within` too. A run takes its turn first and reads
  what changed after, so it checks the files as they are when it starts. What a run starts goes on in its turn (`Turn::share`), a level
  deeper, so a script under `within` may call `cargo verify`.
- `packages.rs`: the workspace as `cargo metadata` tells it, and what a changed file reaches (`Workspace::reached`): the test
  programs of its crate and of every crate over it. Nothing to add for a new crate. A file that is no source reaches what names it: `named`
  reads the paths written in every source (`include_str!`, `include_bytes!`, a test's `join("../testdata/a.jpg")`, a build script's), each
  from the source's folder, the crate's and the repository's. A path a test puts together of parts counts by the longest part that names a
  folder. `testdata/` also reaches all of its crate's tests, `OUTSIDE` has the folders read by a name no source writes, `APART` those nobody reads but by name, and any other
  file no source names reaches everything. `may_have` leaves out of a run by a test's name the programs whose sources don't have the word; a crate with a
  macro that makes tests is never left out. A source no `mod` names is built by nobody and its tests are missed by nobody, so
  `every_source_is_a_module_of_its_crate` fails on one.
- `load.rs`: how many processors the builds and the tests may work on, one budget of tokens that Cargo and the compiler draw from too (the
  jobserver protocol). A seventh of the processors is never touched. Those that other programs keep busy are taken off, and while less than
  `COMFORT` (5500 MB) is free two more go with each look, until each program has the one thread it cannot do without. They come back
  as the load goes. Nothing that has begun is stopped for this, so work slows down where it used to be thrown away. A build starts with as many
  as the free memory holds (`begin`, `EACH` for one). A stopped program takes the tokens it held with it, and `settle` puts them back.
- Two things are built apart, with a lock file of their own: `crates/ui-rune` and the plugins' sample (`APART`). Their builds are `--locked`, so a
  manifest changed here can break them unseen: whenever the applications are linted as shipped, `locks` checks both files too. Rune's tests are
  not part of `cargo verify all`: `cargo verify within 9000 cargo rune-test`.
- `guard.rs`: the last resort. One thread looks at every process five times a second. A program starts when what it is expected to take fits
  in the free memory over `FLOOR` (3000 MB), and with less than that free for three seconds the one started last is stopped and
  tried again with few threads. A program there is no room for in 20 minutes (`PATIENT`) is a failure, and so is one nobody can watch: after 15
  seconds without a look (`BLIND`) whoever waits reads the free memory alone, and stops what runs unless there is `COMFORT` of it. The first look
  at every process takes 40 ms, and half a minute while other programs keep every processor busy. It watches and stops, since a hard limit takes system calls and so `unsafe`, which the workspace forbids.
  `cargo verify within 5000 PROGRAM ARGUMENTS...` puts any other program under it, an import of a large project for one.
- `shards.rs`: one test at a time in each process. **Each test that was chosen ends with a result it said itself, or the run fails**: a
  process that can't start, that crashes, ends as if all were well, says all passed and exits badly, or runs over its time (`LIMIT`) is reported with the test
  that was running and its log, and the tests that hadn't begun go to another process. The property campaigns, sweeps and drawing tests also share out their own work, and
  take a token for each of those threads (`P_THREADS`, `RAYON_NUM_THREADS`). The full hostile parameter sweep has a 90-minute
  deadline when the runner can assign at most two workers. Other batches keep the 30-minute deadline. Timings in `target/verify/<program>.times.json` put the
  longest tests first. Without `all` or a name, the core's tests that took more than a minute (`LONG`) when they last passed are left
  out and counted. One that never ended is run again. A filter selects tests before the runner copies any binary.

## What keeps a build short

The compiler reads a crate on one processor, and an edit builds its crate and all those over it. So:

- **Code goes in the lowest crate that has what it needs**, and `cargo verify model`, or any crate's short name, checks that crate alone.
- **One build of each crate for all** (`every_selection_shares_the_builds_of_the_crates` compares Cargo's plans). The command line, the window and the tests take the same settings (`ci/fast-build.toml`,
  `ci/local-tests.toml`), and the same features whatever is selected: [crates/features](../features/CLAUDE.md) and
  [crates/window-features](../window-features/CLAUDE.md) ask for the union of the outside libraries' features, and a crate whose tests
  want a feature of it depends on itself with that feature for development. `cargo verify` reports a crate built twice in one run, and
  `crates/features` says how to find the library that differs.
- **What ships is another build**, with neither the tests' features nor these settings. `cargo verify all`, `cargo verify lint` and a run after a
  change of a `Cargo.toml` check that the applications compile that way.
- **What only tests need is let go of at run time.** The core's twins (`oracles`) are in every local build and in none that ships. An
  application's `main` and the window's tests call `oracles::let_go()`.
- **Nothing the lowest crates read changes with every edit.** The build identity is a crate only programs depend on and leaves tests out, and the
  catalogs name a message's file without its line.
- **Local binaries.** `cargo verify build` makes the desktop and the CLI in `target/debug` with the test source identity, beside the
  tests' artifacts. No tests run.
- **Incremental, always.** `CARGO_INCREMENTAL` on and off are two builds.
- **No whole-program pass** (`-Clto=off`, a flag and not the profile's `lto = "off"`, which Cargo gives some builds of a library and not others). Your own
  `RUSTFLAGS` in the environment takes its place: leave it unset. An optimised build otherwise ends in "thin local" LTO, which every changed line starts
  over. To see where a build's time goes, run the compiler's own call (`cargo ... -vv` prints it) again with `RUSTC_BOOTSTRAP=1`
  and `-Ztime-passes`.
- **Few test programs.** Each one holds the whole core and is linked again after any change of it: one for a crate, four for `core-tests`.
- **The core knows nothing of the library reader or the Archicad importer**, not even in its tests: an application gives them to its session.
- **Outside crates are optimised.** They are built once; the window's tests spend most of their time in them.
- **The usual priority.** Windows keeps a program that runs behind the others to a processor's slow cores, where the compiler, on
  one core most of the time, takes twice as long. What the machine's user needs is left free by the number of threads instead.

A long test is as long as its slowest thread: cases that don't need each other run at once (`at_once` in [test support](../test-support/CLAUDE.md)), and what a
test repeats for a model nothing changed it does once. In tests a session holds the check of what a command changed to the check
of the whole model, for its first 200 commands and then for one of sixteen (`Session::held_to_whole`).
