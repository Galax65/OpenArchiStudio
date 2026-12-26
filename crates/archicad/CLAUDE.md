# openarchistudio-archicad

Archicad's projects (PLN) read as a model, and the one place that gives a session its Archicad readers. What is read, how and what
isn't yet is in the [README](README.md); the libraries are read by [the library reader](../object-library/CLAUDE.md).

- **It stands over the core, and the core never names it.** `attach(session)` sets `Session.project_reader` (a PLN),
  `object_reader` (`library_scan`, `library_import`) and `library_reader` (a project's own libraries). The desktop, the command
  line with its MCP server and Rune call it for each session they make; a session without it says it has no reader.
- **An edit here builds this crate and the programs over it, never the core.** Keep it so: what the core needs of a reader is a function
  in a field of `Session`, with a type the core owns (`engine::ProjectReader`, `engine::Imported`).
- **Tests**: `cargo verify archicad`. The records are tested here on bytes made in the test. What a script makes of a part is tested with the
  command line's tests (`object_reader.rs`), which attach these readers as the program does.
- **Rules**: no case for one library or one project; the original PLN is opened read-only and never written.
