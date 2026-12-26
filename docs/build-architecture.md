# Splitting the core and speeding up its builds

The goal: from an edit to its test result in the least time, with the machine still usable for other work. This file holds the audit,
the decisions, the measurements and what is left, so the work can go on from here. How the checks run is in
[crates/verify/CLAUDE.md](../crates/verify/CLAUDE.md).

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
   now `#[cfg(any(test, feature = "oracles"))]`, so tests outside the crate are held to the same checks. Only
   `crates/core-tests` asks for the feature, as a development dependency, so no application is built with it.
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
one of its functions already takes 21 s; cutting it needs its types separated from their rules first.

### 4. One build of each crate for every local selection

- Cargo gave each selection of packages its own features of the shared libraries, and so its own build of all that stands on them.
  `crates/features` and `crates/window-features` ask for the union. The plans of the tests of one crate, of the core, the integration tests, the window and the
  whole workspace were compared unit by unit (`--unit-graph`): the core's crates are the same unit in all of them.
- The checks built into the core for tests were a feature that applications did not have, and so another build of all of it. Every
  local build has them now, and an application lets go of them at its start (`oracles::let_go`). What ships is built without
  the feature.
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

