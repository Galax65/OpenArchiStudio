# OpenArchiStudio

## Engineering rules

- Write new application code, importers, object evaluation, converters and project tools in Rust. Keep one implementation shared by the desktop, CLI and MCP. Existing scripts are migration inputs. Do not extend them into a second implementation.
- The native workflow must work offline without Python, a script runtime, another CAD installation, vendor utilities or subprocess bridges. Treat object descriptions as data. Parse and validate them in Rust. Never run arbitrary code from a project or a library.
- Keep the default build small. Reuse workspace crates, justify new dependencies and isolate optional file readers from the model. For performance-sensitive changes compare time, peak memory and output size on the same workload. Keep expensive work off the UI thread.
- Use OpenArchiStudio terminology and commands. Design around the architect's task. Use `object`, `variant` and `library` consistently in the UI, code, modules, file names, examples and tests.
- OpenArchiStudio has not shipped yet. Remove obsolete commands, shortcuts, response shapes and compatibility shims when replacing an unreleased workflow. Update callers and scenarios in the same change. Do not retain aliases such as `family` just to run old scripts. Keep external terminology and file quirks at import boundaries. Preserve actual user project data, stable IDs, undo and export behaviour.
- Create the built-in library from scratch. Use other products as references for tasks and expected behaviour only. Keep user imports separate. Never bundle vendor objects, scripts, artwork, translations or converted assets. Use original examples for versioned tests.

## Fast builds and tests

- Follow the user's explicit verification instructions. For documentation-only changes, review the diff and run `git diff --check`. Skip builds and tests unless requested.
- Before starting Cargo, check for active jobs and usable artifacts. Reuse the toolchain, Cargo cache, target directory, features and profile across iterations. Avoid `cargo clean` unless a specific cache problem warrants it.
- Batch related edits. Run the smallest check that exercises the change. Select the affected package and test target, then combine related name filters after `--` in one invocation. Confirm the expected tests actually ran. Repeat a passing check only when its inputs or dependencies change.
- Reuse a current CLI for edits to external sample data. Rebuild the affected binary when Rust code or embedded catalog data changes. Use `--offline` when dependencies are cached.
- Run heavy jobs sequentially on this workstation. Check for an existing run before starting another. Overlapping full suites, release builds and WSL builds can exhaust memory. Windows cannot relink a running test executable. Use the wait for independent review or documentation.
- Reserve full suites, workspace-wide Clippy, cross-platform checks and release builds for a stable checkpoint or changes that require them. Run each required check once on that revision. Benchmark with CPU and memory available. Record the revision, failures and pending checks when handing off unfinished work.

For focused core tests, keep the same fast development settings and replace the example filters with the relevant names.

```powershell
cargo test --locked --offline --config ci/fast-build.toml --config profile.dev.package.openarchistudio-core.opt-level=0 -p openarchistudio-core --lib -- tests::sheets_hold_views_at_a_scale_and_print_to_pdf sheet::tests::
```

For a full core run, omit the `opt-level=0` override and the test filters. The optimized core takes longer to compile but runs large scenes faster. Switching profiles can trigger a rebuild.

See the [object and library plan](docs/object-library-plan.ru.md) for milestones and the [object format guide](tools/object-library/README.md) for implemented workflows and current limitations. The [engineering guide](CLAUDE.md) documents current modules, checks and conventions.
