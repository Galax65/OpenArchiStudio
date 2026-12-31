# Splitting the core and speeding up its builds

The goal: from an edit to its test result in the least time, with the machine still usable for other work. This file holds the audit,
the decisions, the measurements and what is left, so the work can go on from here. How the checks run is in
[crates/verify/CLAUDE.md](../crates/verify/CLAUDE.md).

## Current dependency layout

The seven local crates below still form the OpenArchiStudio core. Two of them, `geometry` and `formats`, also
use `bimcraft-core` from the [pinned submodule](bimcraft.md). The root workspace excludes the upstream workspace.
The editor and CLI share the same library build. The separate Rune workspace has its own lockfile.
Initialize the submodule before running Cargo. A pin change reaches both local crates and the editor, CLI and
import tests above them. The measurements below describe the revisions on which they were taken.

## What was wrong

Measured on 2026-12-26 at `0a3e8c680`: 28 threads, 32 GB, Windows, `x86_64-pc-windows-gnu`, rustc 1.100.1.

- `openarchistudio-core` is one crate of about 370,000 lines in 552 files. 149 of its top modules hold only tests (66,000 lines), and
  as many lines again of tests stand in or beside the modules they check. 151 of the 176 other modules, 243,000 lines, depend on
  each other in one cycle.
- The unit tests are a second build of the whole core. An edit of one test compiles both: its 81 s are the core's tests, and the
  28 s after that the ordinary library with everything over it, because the library's build identity read the test sources too.
- What an edit costs isn't the module it is in. The compiler keeps every use of a shared generic (`Vec`, `BTreeMap`, sorting,
  `serde_json`) in one object file for the whole crate: 13.9 MB for `Vec`, 9.9 MB for `Iterator::map`, 5.3 MB for `BTreeMap`. An edit
  that uses one of them with a new type, or moves a line that does, makes that whole file again, on one thread. An edit of
  `geom::hull` made 70 of 1,530 objects again, 87 MB of them; one that touched no generic made one, 0.2 MB.
- What no edit avoids in the test build: 13.7 s to expand its macros, 6 s to write the incremental state, 5 s to work out what to
  generate, 3 s to link. The linker is not the problem, and a faster one would save two seconds at most.

A crate of its own has generics, macros and incremental state of its own, so each of these shrinks with the crate.

## Decisions

1. **The checks built into the core are a feature.** The core holds its shortcuts to the whole computation in tests (`sync_oracle`,
   the twins named `..._everywhere`, the counters). These were `#[cfg(test)]`, which only the core's own unit tests can see. They are
   now `#[cfg(any(test, feature = "oracles"))]`, so tests outside the crate are held to the same checks. Development dependencies and
   `cargo verify` alone ask for the feature: every local build has it, and nothing that ships does.
2. **Tests that drive the core from outside live outside.** `crates/core-tests` has four programs, by area. An edit of a test
   compiles its program and never the core.
3. **The build identity belongs to the applications**, not to the lowest crate.
4. **Crates follow the layers the code has**, from the bottom: what depends on nothing of the model first.

## Baseline

Warm caches, 12 jobs, one run each. Each edit adds a line to a function (`model`: a field to `Model`). "Tests" is the build of
the core's unit tests, "apps" the desktop and the command line.

| Edit | Tests, s | Peak, MB | Processor, s | Apps, s | Peak, MB | Processor, s |
|---|---:|---:|---:|---:|---:|---:|
| none | 0.4 | | | 0.6 | | |
| a core test (`scale_tests.rs`) | 81.3 | 7284 | 90 | 27.8 | 4564 | 38 |
| `openarchistudio-test-support` | 42.9 | 6566 | 42 | 0.7 | | |
| `geom.rs`, `hull` | 129.6 | 9324 | 661 | 94.1 | 6304 | 530 |
| `object.rs`, `truth` | 91.5 | 7475 | 119 | 54.5 | 5680 | 88 |
| `pln/hatch.rs`, `pattern` | 46.1 | 6755 | 54 | 29.7 | 4856 | 51 |
| `commands.rs`, `open_file` | 121.4 | 9182 | 344 | 86.2 | 6188 | 269 |
| a field in `Derived`, which every model holds | 192.1 | 10192 | 1266 | 124.6 | 9314 | 864 |
| the core's tests from nothing, outside crates built | 338.0 | 10869 | 1671 | | | |

## Result

The same edits, the same machine and settings, 12 jobs, on 2026-12-26 after stage 8. "Its crate" is the build of the edited crate's own tests, "all" then
that of the core's crates and `core-tests`, and "apps" of the desktop and the command line after those. Before, the first two were one program.

| Edit | Before: tests | Its crate | All | Before: apps | Apps |
|---|---:|---:|---:|---:|---:|
| **Time, s** | | | | | |
| none | 0.4 | 0.4 | 0.4 | 0.6 | 0.7 |
| a core test | 81.3 | 6.4 | 5.9 | 27.8 | 0.7 |
| `openarchistudio-test-support` | 42.9 | 7.0 | 9.4 | 0.7 | 0.7 |
| `geometry`: `hull` | 129.6 | 3.8 | 28.8 | 94.1 | 14.3 |
| `parametric`: `truth` | 91.5 | 8.1 | 29.1 | 54.5 | 14.4 |
| `archicad`: `pattern` | 46.1 | 7.6 | 0.4 | 29.7 | 6.2 |
| a command: `open_file` | 121.4 | 14.6 | 22.9 | 86.2 | 13.4 |
| a function of `model`: `check_element` | | 19.9 | 35.6 | | 13.6 |
| a field every model holds | 192.1 | 36.1 | 104.0 | 124.6 | 28.8 |
| a function of the window: `tidy` | | 25.0 | 0.4 | | 15.8 |
| **Most memory, MB** | | | | | |
| a core test | 7284 | 793 | 782 | 4564 | 101 |
| `openarchistudio-test-support` | 6566 | 809 | 2673 | | 102 |
| `geometry`: `hull` | 9324 | 345 | 4039 | 6304 | 1952 |
| `parametric`: `truth` | 7475 | 867 | 3643 | 5680 | 1972 |
| `archicad`: `pattern` | 6755 | 636 | 74 | 4856 | 1864 |
| a command: `open_file` | 9182 | 1156 | 2244 | 6188 | 1941 |
| a function of `model`: `check_element` | | 2234 | 4998 | | 1889 |
| a field every model holds | 10192 | 2984 | 5877 | 9314 | 2627 |
| a function of the window: `tidy` | | 3115 | 74 | | 2158 |
| **Processor, s** | | | | | |
| a core test | 90 | 6 | 6 | 38 | 1 |
| `openarchistudio-test-support` | 42 | 7 | 36 | | 0 |
| `geometry`: `hull` | 661 | 6 | 89 | 530 | 22 |
| `parametric`: `truth` | 119 | 15 | 99 | 88 | 23 |
| `archicad`: `pattern` | 54 | 8 | 0 | 51 | 8 |
| a command: `open_file` | 344 | 24 | 81 | 269 | 20 |
| a function of `model`: `check_element` | | 36 | 153 | | 21 |
| a field every model holds | 1266 | 201 | 971 | 864 | 62 |
| a function of the window: `tidy` | | 32 | 0 | | 17 |

One part after another, after one edit: `cargo verify core snap::`, `integration agent_docs`, `window dock`, `build`. A crate of the core is built once,
by whichever part comes first, and the later ones build what is theirs alone.

| Edit | core | integration | window | build | Core crates built after the first part |
|---|---:|---:|---:|---:|---:|
| `geometry`: `hull` | 27.9 s, 4166 MB | 3.4 s, 646 MB | 21.8 s, 2922 MB | 13.2 s, 1971 MB | none |
| a command: `open_file` | 23.1 s, 2330 MB | 3.5 s, 644 MB | 21.6 s, 2832 MB | 12.6 s, 1978 MB | none |
| a field every model holds | 98.5 s, 8820 MB | 7.3 s, 787 MB | 41.8 s, 3657 MB | 26.9 s, 2759 MB | none |
| none | 0.4 s | 0.4 s | 0.6 s | 0.7 s | nothing is built |

The third row's 8820 MB is with every thread, as the machine had the memory free; the table above has the same edit at 12 jobs.

From nothing, with 190 crates from outside: 268.8 s, 7903 MB and 3166 s of processor time for the core's tests, then 11.2 s for `integration`, 179.2 s for
the window and 89 s for the two applications. Before, the core's tests alone took 338.0 s and 10,869 MB with the outside crates built already.

| On disk, MB | Before | Now |
|---|---:|---:|
| the core as a library | 252 | 252 in seven, 43 of them `core` |
| the core's unit tests | 173 | 132 |
| the compiler's state of the core for one build | 1400 to 1950 | 253 for `core`, 655 for `model` |

## Stages

### 1. The tests that drive the core from outside are a crate of their own

146 modules, 65,700 lines, went from `crates/core/src` to `crates/core-tests`, four programs by area. The names of the tests before and
after were compared: 2,154 are in the new crate and none is missing. In their places 4,135 of the core's tests passed, 13 are ignored as before,
and the 22 that take more than a minute wait for `cargo verify all`. Clippy is clean.

| Edit | Before, s | Peak, MB | Processor, s | After, s | Peak, MB | Processor, s |
|---|---:|---:|---:|---:|---:|---:|
| a core test (`scale_tests.rs`) | 81.3 | 7284 | 90 | 4.5 | 696 | 5 |

The four programs from nothing, with the core they need, take 223 s and 7371 MB. The core's own unit tests are still a second build of
the whole core.

### 2. The Archicad importer is a crate over the core

`crates/core/src/pln` (12,200 lines) is `crates/archicad`. The core named it in one place, `open`, and now calls whatever reader a program
gave its session (`Session.project_reader`), as it already did for library parts. The desktop, the command line, the MCP server and
Rune give theirs with one call, `openarchistudio_archicad::attach`. An edit of the importer no longer touches the core or its tests.

Methods that tied a lower type to a higher one became functions of the higher module (`graphics::dress`, `Wall::axis`,
`groups::repeats`, `view3d::background::paint`, ...). They were what kept the layers in one cycle.

### 3. Seven crates, one over another

`openarchistudio-core` is now `geometry`, `formats`, `parametric`, `model`, `drawing`, `exchange` and `core`
([what each holds](../CLAUDE.md#module-map)). Each begins with `pub use` of the one below, so `openarchistudio_core::...` names what it named before
and no front end, script or test had to change its calls. There is no second implementation of anything, no new trait object and no
call that wasn't there.

A chain rather than a tree: the layers of this code do stand on each other, and what is independent (DXF, clouds, PDF, OSM against sketches or
constraints) is small enough that a crate of its own would save less than the second it costs to link. An unchanged interface costs the
crates above little: they are read again and find nothing to do, about 3 s each at most.

| Crate | Lines | Without tests |
|---|---:|---:|
| geometry | 9,200 | 5,800 |
| formats | 18,900 | 12,600 |
| parametric | 30,200 | 23,500 |
| model | 104,900 | 86,500 |
| drawing | 32,600 | 28,800 |
| exchange | 17,600 | 15,100 |
| core | 52,200 | 47,000 |

The model is still the largest. Its elements, their checks, the walls, stairs, schedules and codes name each other in both directions, and an edit of
one of its functions already takes 20 s; cutting it needs its types separated from their rules first.

### 4. One build of each crate for every local selection

- Cargo gave each selection of packages its own features of the shared libraries, and so its own build of all that stands on them.
  `crates/features` and `crates/window-features` ask for the union. The plans of the tests of one crate, of the core, the integration tests, the window and the
  whole workspace were compared unit by unit (`--unit-graph`): the core's crates are the same unit in all of them.
- The checks built into the core for tests were a feature that applications did not have, and so another build of all of it. Every
  local build has them now, and an application lets go of them at its start (`oracles::let_go`). What ships is built without
  the feature, and without the union of the libraries' features, which only it asks for.
- Plans that were equal still made two builds. `lto = "off"` in the profile is given to what a program is made of and not to a library only
  procedural macros use, and the plan (`--unit-graph`) doesn't show which a unit got. A selection with a test that uses `syn` itself had another `syn`, so another
  `serde`, and so another core: the window's tests built all seven layers again after the core's. The flag `-Clto=off` is the same for every unit.
  `every_selection_shares_the_builds_of_the_crates` (crates/verify) compares the plans of 14 selections and refuses the profile's setting.
- A crate's own tests first took it as a dependency of itself with that feature, which built it twice in a row: 88 s for the model where 35 s do.
  `cargo verify` and the aliases ask for `--features oracles` instead.
- The catalogs of translations name a message's file without its line. The lowest crate compiles them, and each `cargo i18n update` after
  an edit built everything again.

### 5. Files the compiler can share out

The compiler makes a module's code in one piece, on one processor, and again whole after an edit.

- `commands.rs` was 31,600 lines. It is the list of the commands now, and 33 files by area hold what they do.
- `geom.rs` had the small functions everything uses below its algorithms. They are built into the crates above with their line
  numbers, so one line added to `hull` built most of those crates again: 89 s and 582 s of processor time, against 28 s and 87 s for the same
  edit on one line. They have files of their own.

### 6. `cargo verify`

It reads the crates and what stands on what from Cargo, and runs the test programs a change can reach, the changed crates' own first.
How it shares the machine is in [its notes](../crates/verify/CLAUDE.md): a budget of processors that shrinks as other programs work or memory
runs low, where a build used to be stopped at a limit and begun again.

### 7. What an audit of the first six found

Another session went through the commits up to `5add2de8f`. Each of its findings held, and one more came of checking them.

- **The window's tests built the core again.** The cause and its test are under stage 4.
- **Tests left out.** A change of a picture in `testdata/` ran the crate's `tests/` and not the unit tests that read it. What reads a file is
  now taken from the sources that name it, and a file nobody is known to read runs everything.
- **Success without a result.** Where no processor could be had for a process of tests, its tests stayed in the queue and the run passed.
  Every way for a test to end without saying so is now a failure, and each is tried in a test: a process that can't start, crashes, ends early or exits badly.
- **Two heavy runs at once.** `within` took no turn, and a run read what changed before its turn came.
- **Memory.** A build began with every thread whatever was free, and a stopped compiler took its tokens along for good.
- **A busy machine.** Tried with other programs on all 28 threads: the watch takes 28 s for its first look at every process, and `cargo verify` took that for
  a machine it can't watch and stopped the tests. Who waits now reads the free memory itself, and stops them only where it is short.
- **The build identity** left out `crates/oas` and the reader of library parts.
- **What ships didn't compile**, for one commit: its lowest crate named a crate that only the tests ask for. No daily check builds the
  applications without the tests' features, so `cargo verify` now checks them after a change of any manifest.
- `cargo fmt` reads the workspace on one thread, 12 s, longer than most builds: each crate is checked by a process of its own, 6 s for all and under 2 s
  for one but the window's.

The names of the tests in the sources, and not of those that ran, were then compared with the sources before this work. `wall_shape_tests.rs`, 23 tests of
slanted, curved and profiled walls, had lost its `mod` in `13bd3ed41`, long before: nothing built it, and the split left it out for that. All 23 pass and are
back, in `core-tests`, and a test of `cargo verify` now holds every source to being a module of its crate.

### 8. What ships

The applications as they ship were compared with those of `0a3e8c680`, before the core was split: a project of 190 MB opened from Archicad, saved, and
opened again with a schedule and a plan. The saved project is the same byte for byte, and so is the picture.

| Release build of the command line | Before the split | Split | Split, `lto = "thin"` |
|---|---:|---:|---:|
| size, MB | 108.3 | 125.3 | 108.8 |
| opening the Archicad project, s (runs) | 119–133 | 120–138 | 121–142 |
| opening it again with a schedule and a plan, s | 30.6–32.7 | 32.8–33.8 | 30.4–30.9 |
| the build's most memory, MB | over 9312 with 10 threads, 6854 with 4 | 6406 with 14 | 5185 with 14 |

Across crates the compiler inlines only what is generic or very small, which the split cost 6 % of a project's opening. The release profile has the thin
whole-program pass now, which gives it back, and takes 14 MB off the desktop too. Its price is the release build, 671 s after an edit where it was 422 s.
Local builds and tests do without it: it runs again after every changed line.

The builds without the tests' features were driven too: the Archicad reader, library parts, the sample house to PDF, IFC and glTF, and two processes on one
central folder, which hold the build's Git commit for its identity and refuse a program of another build.

## Tried and not kept

- Self dependencies for the tests' features: each crate was built twice in a row, 88 s for the model where 35 s do.
- `opt-level = 0` for `openarchistudio-test-support`, before this work: 197 s and 9062 MB for the core's tests, whose generics it made anew.
- 4096 code units for the core's unit tests alone (`ci/core-tests.toml`): settings that differ are another build of the core.
- A fixed limit of memory for a build: it was stopped near its end and begun again. The number of threads follows the free memory instead.
- `lto = "off"` in the profile, and `syn`, `quote` and `proc-macro2` as dependencies of `crates/features`: the first splits the cache, the
  second hid that and would have put them into what ships.
- The oracles' twins left on in the window's tests: they are the core's checks, and slowed the window's.
- Splitting `impl Model` over more files: about 5 s.

## Not done, and why

- **`model` is one crate.** An edit of one of its functions gives its own tests in 20 s and 2.2 GB, and all the core's in 36 s. Its elements, their
  checks, the library and the schedules name each other both ways, so a cut needs the types apart from the rules, with every `impl Model` that a
  higher crate would own turned into a function. It would shorten one row of the table, the field that every model holds, and that one builds
  everything over it whatever the cut: what it changes is the layout of `Model`.
- **The core's last 66 unit tests** see private parts of the engine. Their program takes 15 s beside four others.
- **`crates/core/src/central`** as a crate of its own: an edit of the commands would still build and link the same programs.
- A selection of one small crate alone (`update`) builds a few outside libraries of its own the first time, 10 s: it stands on nothing the others share.
- Your own `RUSTFLAGS` takes the place of the settings' flag, and with it goes the shared build.
- `target/debug` keeps what earlier settings built. Cargo doesn't remove it by itself.

## The shortest commands

| To | Run |
|---|---|
| see a changed crate's own tests | `cargo verify near` |
| run a few tests of a crate | `cargo verify model schedule::` |
| run a test wherever it is | `cargo verify a_row_of_walls` |
| check everything a change reaches | `cargo verify` |
| get the window or the command line | `cargo verify build desktop`, `cargo verify build cli` |
| check all before a commit | `cargo verify all` |
| run another heavy program | `cargo verify within 6000 PROGRAM ARGUMENTS` |
