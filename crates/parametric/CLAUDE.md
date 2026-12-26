# openarchistudio-parametric

Parametric objects without a building, a crate of [the core](../core/CLAUDE.md) over [formats](../formats/CLAUDE.md): an edit of a formula, a sketch, a
constraint or a solid is checked here, with no engine, drawing or window built.

- `object.rs`, `object/`: objects: formulas, parameters, sketches, constraints, forms and solids, nested objects, title blocks, their
  checks ([each file](../../docs/areas/objects.md#where-the-code-lives), [annotation](../../docs/areas/annotation-objects.md)). `object/passed.rs`: definitions built once and
  remembered. `fixtures.rs`: starter fixtures.
- `adaptive/`: adaptive objects ([each module](../../docs/areas/adaptive-objects.md)).
- `sketch.rs`: sketches solved into outlines and holes. `lines.rs`, `fills.rs`, `pat.rs`: line patterns, fill patterns and PAT files.
- `library.rs`: the kinds of entries, and `HasPart` for an object's parts. `render.rs`, `view3d.rs`: the primitives a drawing is made of, and
  the camera.
- `ifc/classes.rs`: IFC4's element classes, which a generic object exports as.

What an object needs of a model (its text type, its graphics, where it stands) is in [the model crate](../model/CLAUDE.md)'s `object`, and how it looks in
[drawing](../drawing/CLAUDE.md)'s.

Test: `cargo verify parametric`.
