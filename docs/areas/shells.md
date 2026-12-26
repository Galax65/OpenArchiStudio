# Shells

A shell (`Element::Shell`, `shells.rs`) is a surface with layers laid on it: a vault, a dome, a sheet between two lines, a
slab that leans. It is an element of its own as a wall is, with a type (`Types::shell`: a thickness or `layers`, basic or
composite), and matches Archicad's Shell tool.

## What it holds

- `profile`: lines and arcs, one after another, in the shell's own upright plane (x to the right, z up). A profile whose last
  point is its first is closed (a tube). An arc stays an arc: area and length are measured on it, and only what is drawn is
  built of flat panels, `segments` to a whole turn (12 to 256; none, as many as keep it smooth).
- `sweep`: `extruded` along any line of its own axes (out of square with the profile, a skewed or a rising shell), `revolved`
  about its own z by `turn` degrees, or `ruled` over to a `second` profile on a plane (`sheet`) of its own.
- The body lies to the left of the profile as it is drawn; `flip` puts it to the right. The profile is the reference surface,
  so another type's thickness never moves it.
- `outline` and `holes`: closed lines, each on a plane of its own; what they keep or cut goes through square to that plane.
- `edge`: how its ends, its outline's and its holes' edges are cut: `perpendicular` to the surface, `vertical`, or `custom` at
  `edge_angle` (15° to 165°).
- `solid_cuts`: elements whose bodies are cut out of it, as a wall's and an object's are.
- `at`, `offset` and `angle` stand it; `roll` (about its y) and `tilt` (about its x) turn it first.

A plan draws its outline from above and, filled layer by layer, what the plan's plane cuts. `layers {ids, symbol: {display:
"outlines"}}`, **Floor plan display > Outlines only** in the window, leaves the cut out; `projected` brings it back.

## Where the code lives

- `shells.rs`: the data, its axes (`Frame`, `Sheet`), what is checked, mirror and scale. `shells/surface.rs`: the surface as
  panels, and what of it an outline and holes keep. `shells/body.rs`: the layers' closed bodies over it. `shells/placed.rs`: the
  solids where it stands, quantities, its outline from above and what a level plane cuts, and `Built`, the trait it shares
  with placed objects (`component_geometry.rs`), through which cuts and the kept geometry go. `shells/tool.rs`: what a front
  end draws one with. `render/shells.rs`: a plan and a section, layer by layer.
- Commands: `shell`; `modify` (a `profile` and an `outline` are replaced whole; `length` stretches an extruded one along its
  line); `type` with category `shell`; `edit_boundary` (the outer loop is the outline, the loops in it the holes; its own edge
  drawn again is no outline, so it goes on following the shell). `edit_boundary` leaves an outline or a hole on a plane that
  isn't level as it is.
- A wall attached to a shell with `trim_top` is cut by its underside; a railing can stand on one.

## Quantities

`area_m2` is the reference surface left by the outline, the holes and the solid cuts; `openings_area_m2` what the holes take;
`volume_m3` the solids'. A bent layer holds more on the outside of its bend than on the inside, so takeoffs and material
schedules take each layer's own volume, not the area by the thickness.

## In the desktop

Architecture > Shell (`ui-egui/src/shell.rs`). The Options Bar has the method, the profile's shape (arched, slanted, flat),
its height and, for a revolved one, the angle. Extruded takes the profile's line, then how far across; Revolved the axis, then
how far out; Ruled two lines. **Edit Profile** opens the 3D view facing the profile's plane (`workplane::open_profile`);
**Edit Boundary** draws the outline and openings in plan.

## Archicad and IFC

`crates/archicad/src/shells.rs` reads every extruded shell of a PLN, standing anyhow: its profile with arcs, extrusion vector, outline and
holes on their planes, thickness, building material, surface and solid cuts. IFC4 has no shell class: one goes out as an
IfcBuildingElementProxy with ObjectType `Shell`, a body for each layer and their materials.

Tests: `shells/tests.rs` (geometry), `shell_tool_tests.rs` (commands, drawings, schedules, IFC, random edits),
`ui-egui/src/tests/shells.rs`.
