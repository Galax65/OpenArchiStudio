# Materials

Manage > Materials (`crates/ui-egui/src/materials.rs`) is the project's library in three columns. The left lists the materials,
with New (Custom or Standard Color), Duplicate, Delete, a search and a star on each. The middle is how the picked one looks: its surface and its cut
each switch between Pattern and Image. The
right is its cube and its parameters. Every change is a `material` command.

## Surfaces and building materials

A material is a **surface**, how things look, until its `Material::building` (`BuildingMaterial`) makes it a **building material**, what
a layer is built of. A building material has an intersection priority (0 to 999, the higher goes through where elements meet), and its
colour, texture and surface patterns are those of the surface its `finish` names (`Material::follow_finish`). A surface has no priority.

The `material` command's `building` merges over what the material has. A surface given one with no `finish` keeps its look: the command
adds a surface of that look, named after it (`Brick (Surface)`). Other building materials using the old name follow
the new surface, including when a replacement finish was supplied explicitly.

New projects keep the original surfaces and BM-01 through BM-03. The [starter catalogue](../../crates/model/src/model/catalog.rs)
adds 52 building materials and 35 finishes, 24 vector or tonal fills with region types, 10 line patterns with
styles, and 12 layered types across walls, slabs, roofs and ceilings. English, Russian and Italian names follow the
project language, and a building material's classification is the first part of its name. Opening a project does not
install or overwrite attributes. The catalogue is independent of the object library.

The editable priorities place structural steel (940) above concrete (760–850), structural timber (690–710),
masonry (530–670), screeds and boards (340–470), finishes (280–350), insulation (160–240) and membranes (90–110).
These are drawing preferences. Conductivities, and the densities of the materials in `catalog/more.rs`, are in
`crates/model/data/material-properties.json` with the table and row each was read in. Other masses are the project's
generic estimating defaults where available. What has no source stays 0, as heat capacity and embodied energy and
carbon do: add a number only with its source. Check physical values against product data before analysis. The [junction sample](../../samples/README.md#attribute-library-and-junctions)
shows the effect on wall ends and the construction of the adjacent slab.

**Options > Element Attributes > Attribute Manager** opens the same manager as **Manage > Asset Manager**.
Filter materials by role and search by name, code, classification or linked surface. Search composites by name or
layer material. Pick a row to inspect its preview and follow links in either direction. Double-click to edit.
**Composites** opens the layer stacks directly. The new surfaces use real-scale vector patterns on drawings
and [original offline tiles](../../crates/formats/assets/finishes/README.md) or procedural textures in 3D.

The `.oasassets` selection keys `wall_layers`, `floor_layers`, `roof_layers` and `ceiling_layers` transfer a
type's layer stack with its materials, surfaces, fills and pictures. Geometry, framing systems and other
host settings stay in their project. **Replace** retains existing layer IDs by position. **Bring in renamed**
remaps the imported links, including shared finishes. Keep the project's values to reuse a local finish.

- **Materials** lists both. A building material's row ends with its priority; Make Building Material gives a surface one. What comes from
  its surface is greyed, with a link to the surface. Options > Element Attributes > Surfaces… opens the same window as **Surfaces**, with
  Surfaces only ticked (`MaterialsDialog::surfaces`).
- **Building Materials** (`crates/ui-egui/src/constructions.rs`) edits the building materials alone, as one undo step. Its search
  matches names, codes, classifications and linked surfaces. Choose a classification to narrow the results.
  **Materials** and the layer picker in **Edit Type** search the same fields. The ID column shows the code separately.
- **Edit Type** lists the building materials before the surfaces for a layer, by classification and with a search, and shows each
  layer's priority, a dash where it has none.

### Where walls meet

A plan, a section and the 3D view end each layer of a wall by its building material's priority (`walls/run_on.rs` in the model crate,
adapted from BIMCraft's; drawn by `render.rs` and `view3d/joins.rs`). A wall that ends on another's side runs each layer on through that wall's weaker layers, at most to the far side
of its core, never into the finish behind it. At a corner the stronger core runs on and the finishes go round. Where walls cross, the
stronger layer goes through. The weaker layer loses the shared place; of two of one priority, the wall with the lower GUID keeps it, and
at a corner they mitre. One material reads as one, and two different ones have a line between them, also at one priority.

Only straight, upright walls that allow joins and have a building material in every layer take part, and only against walls whose
layers the view draws. A wall with an edited profile, framing, saved contacts or solid cuts keeps its layers as they were, and nothing
runs on into a door or a window. Outlines, rooms, quantities and dimensions are unchanged.

A section, the 3D view and a section box's faces ask for the same layers at every height (`run_on::strata`): the wall is taken in
stretches between the bases, tops, doors and windows of the walls it meets, and each stretch is cut as a plan through its middle is. So
over a low partition the layers it runs through are whole again. A section draws no outline between such walls, only the lines of their
layers. In the 3D view a hidden wall still shapes the layers of its neighbours, as it does their ends; plans and sections leave it out.

### Where a slab meets a wall

Each layer of the slab meets each layer of the wall (`walls/slab_layers.rs` in the model crate): the building material of higher
priority keeps the place, and the slab's at a tie. A concrete slab goes through a wall's blocks and its insulation, while the blocks
stand on it and stop the screed and the floor finish. A layer with a plain surface for material neither cuts nor is cut, and a type of
one layer is the same rule with one layer.

Nothing stops at a core or at an insulation by itself. To keep the insulation running past the slab's edge, draw the slab to the
inner side of the insulation, or give the insulation the higher priority.

The elements' own solids are cut, so plans, sections, the 3D view and volumes have the same junction. IFC exports the bodies whole
and the volumes of the junction (`NetVolume`). A schedule of materials and
a takeoff give each layer what it has left ([quantities](quantities.md)). The junction is worked out from the model each time and
nothing of it is stored.

As they were: a shaped slab, one with upward cuts or with a wall among its solid cuts; a slanted wall of several layers; a wall that
allows no joins; elements whose layers of the model view don't join. A beam cuts a slab of one layer only. A wall with
[opening surrounds](opening-surrounds.md) has the takeoff of its layers from the surround's own pieces, without the junction.

## Patterns

A material's surface and its cut each show a **foreground** over a **background** (`Material::surface`, `cut`, `surface_pattern`,
`cut_pattern`, `surface_color`, `cut_color`, `surface_background`, `cut_background`). A background is a `PatternLayer`: a pattern drawn
in code, or one of the project's fill patterns (`fill`), in its own colour. No colour means the drawing's ink, so a material
without the new fields draws as it always did. `render::material_surface` and `render::cut_layer` draw them, background first.
`Material::fills` and `fills_mut` are every fill pattern a material names: use them wherever a fill pattern's name is checked or renamed.
The drop-downs show each pattern through `render::pattern_swatch`.

## Image fills

In place of both patterns, a surface or a cut may show a picture (`Material::surface_image`, `cut_image`; the `material` command's
`surface_image` and `cut_image`). An image fill is a `Texture` of kind `image`, a tile of it `size` mm across and up, turned and
moved as a texture is, and the project holds its picture in `Model::images` as a texture's. Its file is held to
`texture::FILL_MAX_BYTES` (8 MB) and kept at `FILL_MAX_SIDE` (512 px a side), smaller than a texture's, because a plan draws it
pixel by pixel: `render::image_fill` lays a `Prim::Image` over the ring's box on the view, clear outside the ring. A drawing's image
fills cover at most `render::MAX_IMAGE_FILL` pixels between them; past that, the rest fill in their picture's average colour, with a
note. Patterns show only at Fine detail and a cut image fill only where a layer is wide enough to hold a pattern; a section box's cap
fills in the picture's average colour. `Material::pictures` and `pictures_mut` are every picture a material names (its texture and
its image fills): use them wherever a picture is kept, copied or renamed.

The starter library's Grass, Gravel, Wood, Paving and Water have an image fill on their surfaces and the same picture as their
texture. Their pictures are in `crates/model/assets/materials`, 128 px JPEGs (18 KB in all) that `Picture::bundled` keeps as they are, so a new
project stays small. Water is 50% transparent (`WATER_TRANSPARENCY`). The sources and licences are in that folder's README and in NOTICE. Paving is CC BY 3.0 and must stay credited.

## Parameters

`material` is a category of project parameters (`PARAMETER_CATEGORIES`), with no types (`TYPELESS`). Every material also has the
parameters of `materials::BUILT_IN`: Mark, Description, Class, Keywords, Comments, Manufacturer, Model, Cost and URL. A project parameter
for materials can't take one of those names. Values live in `Material::parameters`, set through the `material` command's
`parameters`. `materials::check` holds them to what each parameter holds. `materials::tidy` leaves out what a file, a favorite or
an inserted material holds of a parameter this project hasn't.

## The cube

`materials::cube` draws the preview: the colour, texture and transparency the 3D view shows, as RGBA, by following each pixel's line
of sight through the cube. It takes any turn and tilt, and is held to `MAX_CUBE` pixels.

## Standard colours

`standard_colors.rs` holds the collections and the `standard_color` command. A colour makes a basic material: its colour, solid on
surfaces and where cut, named `RAL 3020 Traffic red`.

Only openly licensed data ships:

- **RAL Classic** (`ral.rs`): numbers, English names and CIELAB values from the BSD-3-Clause
  [Color](https://github.com/lehins/Color) library, licence in `NOTICE`, converted to sRGB here.
- **CSS named colours**: the W3C's CSS Color specification.

Every other standard is the user's to bring. `import` reads a CSV (`code, name, #rrggbb` or `code, name, r, g, b`) into
`standard_colors.json` beside their favorites, never into a project and never into a package, because those tables have owners:
W3Schools' terms forbid copying its colour tables, and NCS needs a commercial licence from NCS Colour AB. Don't add a collection
without a licence that allows it, and show each collection's source in the picker.
