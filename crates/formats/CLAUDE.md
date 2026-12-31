# openarchistudio-formats

Files and pictures read and written without a model, a crate of [the core](../core/CLAUDE.md) over [geometry](../geometry/CLAUDE.md). What comes in is
hostile: finite numbers, capped counts, memory from the budget (`memory.rs`), and an error that says what is wrong.

- `cloud.rs`, `cloud/`: point clouds read (PTS, XYZ, PLY, LAS, LAZ, E57) and indexed for zoom ([point clouds](../../docs/areas/point-clouds.md)). LAZ is the
  `laz` feature, which the core turns on.
- `dxf.rs` exposes the [BIMCraft reader](../../docs/bimcraft.md) and checks drawing metadata against its limits.
  DWG conversion feeds the same [CAD import](../../docs/areas/cad-import.md) path. `mesh_in.rs`: OBJ and glTF
  ([objects](../../docs/areas/objects.md#imported-3d-models)). `pdf_in.rs`: placed PDFs. `step.rs`: STEP files. `survey.rs`: `ifc_survey`, an IFC file
  counted without its names ([IFC import](../../docs/areas/ifc-import.md#what-a-file-holds-ifc_survey)).
- `osm.rs`, `map.rs`, `geo.rs`, `world.rs`, `places.rs`: OpenStreetMap's buildings, the map and its places ([OSM](../../docs/areas/osm-import.md)). `crs.rs`: map
  projections ([coordinates](../../docs/areas/coordinates.md)).
- `texture.rs`: a texture's picture. `text.rs`, `text/`: text types' fonts (the system's, IBM Plex and our lettering), a note's
  formatting runs and its layout (`text/paragraph.rs`: indents, tab stops, leading, justified and wrapped lines). `pen.rs`: line weights as pens.
- `xlsx.rs`: a one-sheet workbook. `ods.rs`, `odt.rs`: OpenDocument. `project_file.rs`: a project's zip.

Test: `cargo verify formats`.
