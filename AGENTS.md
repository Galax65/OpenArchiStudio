# OpenArchiStudio

## Check BIMCraft before editing

- Start every change and PR review with the [BIMCraft reuse check](docs/bimcraft.md#before-editing). Compare the pinned code, current upstream `main`, tests and pending work for the task. This includes tooling and CI. Do it once per related batch, before designing a local solution.
- Reuse a suitable library API directly. If a reviewed upstream change solves the task, advance the submodule pin and adapt the callers together. Keep the pin for unrelated or unsafe changes. Never merge the engine's Git history into this repository.
- In the handoff or PR, identify the upstream revision and relevant code, what was reused or why local work remains, and what was verified. Flag an offline comparison.

## Credit BIMCraft contributors

- Follow the [attribution guide](docs/bimcraft.md#crediting-bimcraft-work). For a pin update, record both full SHAs and link the upstream comparison in the commit. For a new use of an API or an adaptation, name the original authors, link their full commit SHAs and describe the local changes in the commit body.
- For a direct port of a self-contained commit, use `git cherry-pick -x`. Preserve the original author and co-authors, verify the source reference after conflicts and commit local adaptations separately. Credit substantial rewrites under the local author's name with explicit upstream attribution.
- Prefer proposing shared fixes to BIMCraft first when authorized. Keep application changes here. Add missing credits for published commits to the [BIMCraft credits](docs/bimcraft-credits.md) in a new commit. Never rewrite published history to change attribution.

## Engineering rules

- Archicad is the supported external BIM authoring application for project and library migration. The Revit reader has been removed. Keep RVT, RFA and Revit shared parameter TXT files out of features, build dependencies and verification plans. Keep independent exchange formats such as IFC and DWG.
- Use `.arch` for projects, `.tarch` for templates, `.barch` for recovery copies, `.oas` for objects, `.oaslib` for libraries, `.oasassets` for asset bundles, `.oasparams` for parameter dictionaries, `.oasshared` for shared object parameters, `.oasstd` for standards and `.oaspc` for point cloud indexes. Keep native extensions in the ARCH or OAS namespaces. Accept only current native schema versions. Do not migrate prerelease saves. Do not retain readers, aliases, packaging registrations or test workloads for superseded prerelease formats. Use current files in examples and regression checks. Leave historical evidence and user files intact.
- Write new application code, importers, object evaluation, converters and project tools in Rust. Keep one implementation shared by the desktop, CLI and MCP. Existing scripts are migration inputs. Do not extend them into a second implementation. A tool for developing may be in another language only where Rust cannot do the job, and it is kept in the repository.
- The native workflow must work offline without Python, a script runtime, another CAD installation, vendor utilities or subprocess bridges. Treat object descriptions as data. Parse and validate them in Rust. Never run arbitrary code from a project or a library.
- Keep the default build small. Reuse workspace crates, justify new dependencies and isolate optional file readers from the model. For performance-sensitive changes compare time, peak memory and output size on the same workload. Keep expensive work off the UI thread.
- Use OpenArchiStudio terminology and commands. Design around the architect's task. Use `object`, `variant` and `library` consistently in the UI, code, modules, file names, examples and tests.
- OpenArchiStudio has not shipped yet. Remove obsolete commands, shortcuts, response shapes and compatibility shims when replacing an unreleased workflow. Update callers and scenarios in the same change. Do not retain aliases such as `family` just to run old scripts. Keep external terminology and file quirks at import boundaries. Preserve actual user project data, stable IDs, undo and export behaviour.
- Create the built-in library from scratch. Use other products as references for tasks and expected behaviour only. Keep user imports separate. Never bundle vendor objects, scripts, artwork, translations or converted assets. Use original examples for versioned tests.

## Public examples and private tests

- Use original, synthetic examples for public tests, screenshots, benchmarks and bug reports. Put reproducible input scripts in `samples/` and document the commands and expected results in [samples/README.md](samples/README.md). Generate projects and exports under `target/`. Keep the examples usable offline on a fresh checkout.
- Keep private projects, libraries and every derived file outside Git. Store local test instructions and results in ignored directories. Never publish project names, paths, identifiers, measurements, screenshots, logs or links to private notes in tracked files, commit messages, issues or CI artifacts. This applies even when the input itself is ignored.
- Reproduce a private finding with a new minimal example and fictional metadata. Do not copy or rename the original data. Check redistribution rights for every asset and inspect staged files and images before committing. Before the first public push, review the history of the branch being published as well as its tip.

## Fast builds and tests

- Work from `dev`. Before Cargo, initialize the pinned engine with `git submodule update --init --checkout` on a fresh checkout or after the pin changes. Save local work in the submodule first. Follow the [BIMCraft integration guide](docs/bimcraft.md) when testing upstream revisions or proposing a shared fix.
- Follow the user's explicit verification instructions. For documentation-only changes, review the diff and run `git diff --check`. Skip builds and tests unless requested.
- Before starting Cargo, check for active jobs and usable artifacts. Reuse the toolchain, Cargo cache, target directory, features and profile across iterations. Avoid `cargo clean` unless a specific cache problem warrants it.
- Batch related edits. Run the smallest check that exercises the change: name the part and the tests to `cargo verify` in one invocation. Confirm the expected tests actually ran. Repeat a passing check only when its inputs or dependencies change.
- Reuse a current CLI for edits to external sample data. Rebuild the affected binary when Rust code or embedded catalog data changes. Use `--offline` when dependencies are cached.
- Heavy jobs share this workstation with its user. `cargo verify` runs what fits together and holds it to the free memory; put any other heavy program under `cargo verify within MEGABYTES PROGRAM`. Check for an existing run before starting another, and never overlap full suites, release builds and WSL builds. Use the wait for independent review or documentation.
- Reserve full suites, workspace-wide Clippy, cross-platform checks and release builds for a stable checkpoint or changes that require them. Run each required check once on that revision. Benchmark with CPU and memory available. Record the revision, failures and pending checks when handing off unfinished work.

Run `cargo verify` from the repository root. It checks what the files changed since the last commit can break: their crates and those over them. It gives way to the other programs of the machine, processors and memory both, and waits for another run of itself or of `cargo verify within`, whatever checkout or session that is of. A test that ends without a result, and a name that finds no test, are failures. Its log files are in `target/verify`.

```powershell
cargo verify near                         # the changed crates alone: their own tests, formatting and Clippy
cargo verify model schedule::             # a crate by its short name, the tests whose names hold these words
cargo verify a_row_of_walls               # a test wherever it is
cargo verify                              # everything the change reaches
cargo verify plan                         # what that would run, without running it
cargo verify build desktop                # the editor in target/debug, or cli, or both without a name
cargo verify all                          # everything a commit needs, Clippy, formatting and the longest tests too
```

The parts are `fmt`, `objects` (the reader of library parts, seconds), `core` (the core's crates and `core-tests`), `integration` (the core and the command line driven from outside), `window` (the window's tests and the small crates') and `lint`. Work with `near`, a crate or a test's name, and run the plain command when the change is whole. Two dozen core tests take more than a minute each: `cargo verify` leaves them out and says how many, and `cargo verify all` or a test's name runs them. The tool is [`crates/verify`](crates/verify/CLAUDE.md), which says what keeps a build short.

The aliases `core-test`, `core-tests`, `integration-test` and `window-test` run the same builds under Cargo alone, four jobs at a time, for a debugger or another platform's shell. `rune-test` has its own lockfile and target directory (`target/oas-rune`) and skips optional readers and dependency debug information. Use the full feature set when changing those readers. For a build time breakdown, add `--timings` before `--`.

Use `cargo verify build` for manual testing: it shares every artifact with the tests. Both take a test-only source fingerprint (`ci/local-tests.toml`), so staging files and committing leave them reusable. Use a normal build for worksharing with the Git identity. Don't alternate between `CARGO_INCREMENTAL` on and off in one edit loop: each has its own build of the core.

See the [object and library plan](docs/object-library-plan.ru.md) for milestones and the [object format guide](tools/object-library/README.md) for implemented workflows and current limitations. The [engineering guide](CLAUDE.md) documents current modules, checks and conventions.
