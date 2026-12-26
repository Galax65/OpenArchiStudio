# openarchistudio-core-tests

The tests that drive [the core](../core/CLAUDE.md) from outside, mostly through its commands. A crate of its own, so that an edit of a
test builds that test's program and not the core: 5 s and 700 MB, where a module of the core's own tests took 81 s and 7 GB.

- **Four programs, by area**: `engine` (the house, the sweep of every command, framing, IFC, export), `objects` (objects, symbols,
  title blocks, curtain walls, the random edits every cache is held to), `building` (walls, rooms, roofs, structure, circuits,
  coordinates, a project's history) and `views` (views, dimensions, lines, clouds, imports, parameters, Co-Work). A new file is a
  module of the `main.rs` it belongs to. Each program holds the whole core, so another one is made only when one of these
  takes long to build.
- **The core is built with its `oracles`** here: a command's check of what it changed is held to the check of the whole model, and the
  twins and counters the tests read are there. It is a development dependency, so no application gets it.
- **What a test needs of the core is public.** Make an item `pub` rather than moving the test inside; helpers both crates' tests use
  are in `openarchistudio_core::testing`, and what needs no model is in [test support](../test-support/CLAUDE.md).
- Run them with `cargo verify core <part of a name>`.
