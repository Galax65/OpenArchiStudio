# openarchistudio-drawing

A model drawn, a crate of [the core](../core/CLAUDE.md) over [the model](../model/CLAUDE.md). It changes nothing in a model. Drawings are tested through their
output: the pixels of the PNG, the primitives of the display list.

- `render.rs`: plans, sections and elevations (a display list to SVG and PNG, and picking); `render/regions.rs`: region and model
  foreground compositing; `render/dimensions.rs`: dimensions, as their types say; `render/again.rs`, `render/section_again.rs`: what is drawn again after an
  edit. `render/apart.rs`: passes that draw each element by itself, on every core. `alignment.rs`: smart snapping's guides. `underlay.rs`: a view's underlay drawn.
- `view3d.rs`: the 3D scene, its software rasterizer and picking; `view3d/gpu.rs`: its graphics card mesh and picking; `view3d/caps.rs`: what a
  section box cuts, filled; `view3d/joins.rs`: walls' layers where they meet; `view3d/tris.rs`: its triangles, each shape held once; `view3d/background.rs`: its background;
  `view3d/shape_picks.rs`: what Shape Editing picks and snaps to, in plans too; `view3d/update.rs`,
  `view3d/fragments.rs`, `view3d/screen.rs`: the scene brought up to date; `view3d/patch.rs`: an edit's scene as a patch over the one before ([the spatial core](../core/CLAUDE.md#the-spatial-core)). `gltf.rs`: the scene as glTF 2.0
  binary (.glb). `dims3d.rs`: dimensions in 3D views. `triad.rs`: the axis triad, its picks and turns. `orient.rs`: Orient to View.
- `sheet.rs`, `sheet/`, `pdf.rs`: sheets, details, panel schedules on sheets, their PDF. `title_starters.rs`: title block starters, UA form 3, DXF.
- `handles.rs`: the handles a selected wall or column has in a 3D view. `object/views.rs`: an object's own views.

Area: [views and graphics](../../docs/areas/views-and-graphics.md). Test: `cargo verify drawing`.
