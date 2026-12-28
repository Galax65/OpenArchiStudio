# openarchistudio-geometry

The lowest crate of [the core](../core/CLAUDE.md): what knows of no object and no building. Everything over it is built again when it
changes, so keep it small and general.

- `geom.rs`, `geom/`: plan geometry. The small functions everything uses (`point`, `rings`, `segments`) are apart from the algorithms: the
  crates above build them into their own code, with their line numbers, so a line added over one builds those crates again.
  `curves.rs`: a line's shapes, split and joined. `skeleton.rs`: the straight skeleton (roofs by footprint).
  `triangulation.rs`: constrained Delaunay triangulation in plan, exact on a 0.01 mm grid (shaped floors' tops: [shape editing](../../docs/shape-editing.md)).
  `csg.rs`: solids cut from solids. `polyhedron.rs`, `polyhedron/`: a body of flat faces, made and edited (what a morph is). `walls.rs`: a wall's axis. `chain.rs`: joining lines end to end.
- `ids.rs`: ids and GUIDs. `shared.rs`: copy-on-write definitions and their identities. `units.rs`, `language.rs`: units, and a project's
  language, its words compiled by `build.rs` from `translations/project`. `font.rs`: our own lettering.
- `memory.rs`: what reading a file may take of memory, a budget from what's free, checked as the reader goes. `progress.rs`: a long
  command's progress and Cancel.
- `model.rs`, `dims.rs`, `view3d.rs`, `render.rs` and others hold the constants and small types of modules that live higher.

Test: `cargo verify geometry`.
