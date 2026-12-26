# openarchistudio-exchange

A model and other programs, a crate of [the core](../core/CLAUDE.md) over [drawing](../drawing/CLAUDE.md), which the exports of pictures and pages need.

- `ifc.rs`: IFC4 written; `ifc/v2x3.rs`: IFC2x3, the IFC4 writer's file turned as it is written (its table: `ci/ifc2x3_table.py`).
- `import.rs`: IFC read; `import/shapes.rs`: turned and swept solids and advanced B-reps ([IFC import](../../docs/areas/ifc-import.md),
  [grid exchange](../../docs/areas/ifc-exchange.md)).
- `export/`: the export engine, which `export` and `save` go through: each format behind one trait (`export/formats/`), pages laid out
  (`page.rs`), file names from templates (`naming.rs`) ([export](../../docs/areas/export.md)).
- `bcf.rs`: BCF viewpoints. `crosscheck.rs`: independent quantity tables compared with native schedules ([schedules](../../docs/areas/schedules.md)).
- `insert.rs`: Insert from File. `link.rs`, `link/manage.rs`: linked models, other projects' built elements drawn in, never edited, and Manage
  Links.

IFC is tested through the entity references in the STEP file. Test: `cargo verify exchange`.
