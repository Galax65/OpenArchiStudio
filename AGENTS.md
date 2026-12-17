# OpenArchiStudio

## Engineering rules

- Write new application code, importers, object evaluation, converters and project tools in Rust. Keep one implementation shared by the desktop, CLI and MCP. Existing scripts are migration inputs. Do not extend them into a second implementation.
- The native workflow must work offline without Python, a script runtime, another CAD installation, vendor utilities or subprocess bridges. Treat object descriptions as data. Parse and validate them in Rust. Never run arbitrary code from a project or a library.
- Keep the default build small. Reuse workspace crates, justify new dependencies and isolate optional file readers from the model. For performance-sensitive changes compare time, peak memory and output size on the same workload. Keep expensive work off the UI thread.
- Use OpenArchiStudio terminology and commands. Design around the architect's task. Keep external terminology, file quirks and legacy aliases at the import and migration boundaries. Preserve existing project data, stable IDs, undo and export behaviour during migrations.
- Create the built-in library from scratch. Use other products as references for tasks and expected behaviour only. Keep user imports separate. Never bundle vendor objects, scripts, artwork, translations or converted assets. Use original examples for versioned tests.

See the [object and library plan](docs/object-library-plan.ru.md) for milestones and the [object format guide](tools/object-library/README.md) for implemented workflows and current limitations. The [engineering guide](CLAUDE.md) documents current modules, checks and conventions.
