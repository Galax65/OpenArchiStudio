# OpenArchiStudio

## Engineering rules

- Archicad is the supported external BIM authoring application for project and library migration. The Revit reader has been removed. Keep RVT, RFA and Revit shared parameter TXT files out of features, build dependencies and verification plans. Keep independent exchange formats such as IFC and DWG.
- Use `.arch` for projects, `.tarch` for templates, `.barch` for recovery copies, `.oas` for objects, `.oaslib` for libraries, `.oasassets` for asset bundles, `.oasparams` for parameter dictionaries, `.oasshared` for shared object parameters, `.oasstd` for standards and `.oaspc` for point cloud indexes. Keep native extensions in the ARCH or OAS namespaces. Accept only current native schema versions. Do not migrate prerelease saves. Do not retain readers, aliases, packaging registrations or test workloads for superseded prerelease formats. Use current files in examples and regression checks. Leave historical evidence and user files intact.
- Write new application code, importers, object evaluation, converters and project tools in Rust. Keep one implementation shared by the desktop, CLI and MCP. Existing scripts are migration inputs. Do not extend them into a second implementation. A tool for developing may be in another language only where Rust cannot do the job, and it is kept in the repository.
- The native workflow must work offline without Python, a script runtime, another CAD installation, vendor utilities or subprocess bridges. Treat object descriptions as data. Parse and validate them in Rust. Never run arbitrary code from a project or a library.
- Keep the default build small. Reuse workspace crates, justify new dependencies and isolate optional file readers from the model. For performance-sensitive changes compare time, peak memory and output size on the same workload. Keep expensive work off the UI thread.
- Use OpenArchiStudio terminology and commands. Design around the architect's task. Use `object`, `variant` and `library` consistently in the UI, code, modules, file names, examples and tests.
- OpenArchiStudio has not shipped yet. Remove obsolete commands, shortcuts, response shapes and compatibility shims when replacing an unreleased workflow. Update callers and scenarios in the same change. Do not retain aliases such as `family` just to run old scripts. Keep external terminology and file quirks at import boundaries. Preserve actual user project data, stable IDs, undo and export behaviour.
- Create the built-in library from scratch. Use other products as references for tasks and expected behaviour only. Keep user imports separate. Never bundle vendor objects, scripts, artwork, translations or converted assets. Use original examples for versioned tests.

## Fast builds and tests

- Follow the user's explicit verification instructions. For documentation-only changes, review the diff and run `git diff --check`. Skip builds and tests unless requested.
- Before starting Cargo, check for active jobs and usable artifacts. Reuse the toolchain, Cargo cache, target directory, features and profile across iterations. Avoid `cargo clean` unless a specific cache problem warrants it.
- Batch related edits. Run the smallest check that exercises the change: name the part and the tests to `cargo verify` in one invocation. Confirm the expected tests actually ran. Repeat a passing check only when its inputs or dependencies change.
- Reuse a current CLI for edits to external sample data. Rebuild the affected binary when Rust code or embedded catalog data changes. Use `--offline` when dependencies are cached.
- Heavy jobs share this workstation with its user. `cargo verify` runs what fits together and holds it to the free memory; put any other heavy program under `cargo verify within MEGABYTES PROGRAM`. Check for an existing run before starting another, and never overlap full suites, release builds and WSL builds. Use the wait for independent review or documentation.
- Reserve full suites, workspace-wide Clippy, cross-platform checks and release builds for a stable checkpoint or changes that require them. Run each required check once on that revision. Benchmark with CPU and memory available. Record the revision, failures and pending checks when handing off unfinished work.

Run `cargo verify` from the repository root. It checks what the files changed since the last commit can break, holds every build and test run to the memory the machine has free and shares the tests out over the processors, the longest first. Its log files are in `target/verify`.

```powershell
cargo verify                              # by what changed
cargo verify core pen_sets symbol_region  # one part, the tests whose names hold these words
cargo verify build                        # local desktop and CLI in target/debug, sharing the test cache
cargo verify build desktop                # just the editor, or use build cli for just the command line
cargo verify all                          # everything a commit needs, Clippy and formatting too
```

The parts are `fmt`, `objects` (the reader of library parts, seconds), `integration` (the core and the command line driven from outside), `window` (the window's tests and the small crates'), `core` (the core's own tests) and `lint`. Work in the smallest part first. Two dozen core tests take more than a minute each: `cargo verify` leaves them out and says how many, and `cargo verify all` or a test's name runs them. The tool is [`crates/verify`](crates/verify/CLAUDE.md), which says what keeps a build short.

The aliases `core-test`, `integration-test` and `window-test` run the same builds under Cargo alone, four jobs at a time, for a debugger or another platform's shell. `rune-test` has its own lockfile and target directory (`target/oas-rune`) and skips optional readers and dependency debug information. Use the full feature set when changing those readers. For a build time breakdown, add `--timings` before `--`.

Only `cargo verify core` and `cargo core-test` need `ci/core-tests.toml`. They use it automatically to keep more of the test executable reusable after an edit. Leave the shared core library on its usual profile.

Use `cargo verify build` for manual testing. It builds binaries without running the suites. Like the tests, it uses `ci/local-tests.toml` for a test-only source fingerprint. Staging files and committing documentation leave test artifacts reusable. Changes to core code, project translations or the bundled catalog still invalidate them. Use a normal build for worksharing with the Git identity. Avoid alternating between the two modes in one edit loop, and between `CARGO_INCREMENTAL` on and off. Each has its own build of the core.

See the [object and library plan](docs/object-library-plan.ru.md) for milestones and the [object format guide](tools/object-library/README.md) for implemented workflows and current limitations. The [engineering guide](CLAUDE.md) documents current modules, checks and conventions.
