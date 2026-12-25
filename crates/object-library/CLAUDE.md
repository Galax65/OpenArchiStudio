# Object library import

Use the [source contract](../oas/CLAUDE.md) and the [import examples](../../tools/object-library/README.md). Local parsing, indexing and translation must stay usable offline. Keep vendor formats behind the optional reader. Never execute source scripts. Preserve diagnostics for lost behaviours and keep dependency resolution deterministic. Limit bytes, recursion, work and output. Propagate cancellation before committing.

`placed.rs` translates the parts a project places with their own values. In `convert/`: `gdl.rs` runs a part's scripts into forms and symbols, asking the library's own settings part for its view options. `gdl/flow.rs` has what a script does with conditions and loops, `gdl/settings.rs` what its parameter script sets, `gdl/cut.rs` cutters and wall holes, `gdl/contour.rs` outlines, `gdl/frame.rs` axes. `host.rs` stands a door or a window in its wall: axes, reveal and hole.

The live reader uses explicit loopback discovery and read-only inventory calls. It must not follow redirects, use a proxy or contact a remote service. Keep installation and project validation in the shared command engine.

Use original fixtures and check both the native-only build and the complete feature set. Keep proprietary samples and converted assets out of the repository.
