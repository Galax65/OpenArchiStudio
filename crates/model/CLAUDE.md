# openarchistudio-model

The building model, a crate of [the core](../core/CLAUDE.md) over [parametric objects](../parametric/CLAUDE.md): what a project holds, what must hold
of it, and all that is worked out from it without drawing it or running a command. The rules for elements, ids, the library and the caches
are in the core's notes ([where a change goes](../core/CLAUDE.md#where-a-change-goes), [ids and GUIDs](../core/CLAUDE.md#ids-and-guids),
[the spatial core](../core/CLAUDE.md#the-spatial-core)).

It is the largest crate and everything drawn or run stands on it. A module that no rule of the model reads belongs higher; one that needs
no model, lower.

## The model

- `model.rs`: elements, types, `Model::check` and the queries on it. `ids/revisions.rs`: runtime revision columns. `library.rs`: types, materials and
  objects as entries with ids and GUIDs. `lenient.rs`: what a file holds that this version doesn't know, left out. `derived.rs`, `rooms.rs`,
  `bounds.rs`: what is worked out and kept. `shaped.rs`: a shaped top (its triangulation, planes and pieces), kept by what it is made of.
- `commands.rs`: what commands and rules share: an element as JSON (`element_json`, `element_fields`), numbering, motion.
- `parameters.rs`, `shared_parameters.rs`: project parameters' kinds, scopes and values ([parameters](../../docs/areas/parameters.md)).
  `project_info.rs`: the project's information. `classification.rs`: classification tables ([classification](../../docs/areas/classification.md)).
  `phasing.rs`: phases and design options ([phasing](../../docs/areas/phasing.md)). `groups.rs`: groups' types and members ([groups](../../docs/areas/groups.md)).
  `scope_box.rs`: [scope boxes](../../docs/areas/scope-boxes.md). `selection.rs`: Filter on a selection. `assets.rs`: [assets](../../docs/areas/assets.md).
- `coordinates.rs`: base and survey points, locations, shared coordinates ([coordinates](../../docs/areas/coordinates.md)). `site.rs`: property boundaries
  ([property boundaries](../../docs/areas/property-boundaries.md)).

## Building elements

- `walls.rs` (`walls/index.rs`): faces, mitred caps, outlines; `walls/compound.rs`: compound walls' cores at square corners;
  `walls/run_on.rs`: where each layer ends at a join, by its material's priority, in a plan and at every height ([materials](../../docs/areas/materials.md));
  `walls/slab_layers.rs`: a slab's layers against a wall's, by priority, for the solids and the quantities of both;
  `walls/slant.rs`, `walls/profile.rs`: slanted, profiled walls. `curtain.rs`, `curtain/surface.rs`: [curtain walls](../../docs/areas/curtain-walls.md).
  `shells.rs`: [shells](../../docs/areas/shells.md). `morphs.rs`: [morphs](../../docs/areas/morphs.md); `morphs/plan.rs`: one edited in a plan. `stairs.rs`, `ramps.rs`, `railings.rs`; `framing.rs`: wood framing worked out, never stored. `surround.rs`: [opening surrounds](../../docs/areas/opening-surrounds.md), the layers turned into a door's or a window's jambs and its lintel, worked out for `walls/run_on.rs`.
  `doors.rs`: sectional and roller equipment. `massing.rs`: what an element made from a mass remembers ([masses](../../docs/areas/massing.md)).
  `hosting.rs`, `workplane.rs`: hosted components, reference planes, work planes. `component_geometry.rs`: object geometry reused in an operation; `derived/values.rs`: an object's values, box and plan marks, kept by type and values.
  `cut_bodies.rs`: bodies cut from others, kept by what they were cut from. `contour.rs`: an outline, a line or a wall edited by its nodes and edges. `wand.rs`: the outline at a point of what a view shows, the Magic Wand's.
  `transfer.rs`: the settings an element hands another of its category, the eyedropper's and the syringe's.
  `shell.rs`: OpenStreetMap buildings' shells. Area: [levels, walls and roofs](../../docs/areas/levels-walls-roofs.md).
- `runs.rs`: beams, pipes, conduits and the other straight runs. `profiles.rs`: steel sections. `glue.rs`: a strip footing glued to its wall.
  `rebar.rs`, `reinforce.rs`, `rebar_detail.rs`: bars, bars by rules, a member's sets of bars ([rebar detail](../../docs/areas/rebar-detail.md)). `steel.rs`,
  `quantities.rs`, `takeoff.rs`: [quantities](../../docs/areas/quantities.md). `electrical.rs`, `panel_schedule.rs`: panels and circuits. `network.rs`: the pipe
  network, never stored. Area: [structure and MEP](../../docs/areas/structure-and-mep.md).
- `codes.rs`, `codes/`, `data/codes/`: [building codes](../../docs/areas/building-codes.md). A standard's number goes in the data with its source, never here.
- Sizing and checking, each by its standard, with the rules of the project's codes: `hydrant.rs`, `loads.rs`, `dr.rs`, `bath.rs`, `demand.rs`, `entrance.rs`,
  `building_demand.rs`, `dps.rs`, `conduit.rs`, `nbr5410.rs`, `storm.rs`, `drainage.rs`, `water.rs`, `reservoir.rs`, `plumbing.rs`.

## What a view says

- `graphics.rs`, `graphic_overrides.rs`: Visibility/Graphics, filters and templates (`Look`). `styles.rs`: Object Styles. `lines.rs`, `fills.rs`: line styles,
  detail lines, filled regions. `pen_sets.rs`. `materials.rs`, `ral.rs`, `standard_colors.rs`, `paint.rs`: [materials](../../docs/areas/materials.md).
  `standards.rs`: technical standards. `dims.rs`: dimension types and the Dimension tool. `constraints.rs`: locked and equal dimensions.
  `elevation.rs`, `elevation_types.rs`, `headings.rs`, `grids.rs`, `view_range.rs`, `underlay.rs`, `background_grid.rs`, `drawing_plane.rs`.
  Area: [views and graphics](../../docs/areas/views-and-graphics.md).
- `snap.rs`: where a picked point lands. `align.rs`: pickable alignment edges. `chain.rs`: tangent chains. `draw.rs`: the Draw panel's shapes. `scale.rs`: Scale.
- `schedule.rs`: [schedules](../../docs/areas/schedules.md); `schedule/rows.rs`: their rows, kept between edits; `schedule/edits.rs`: what an edit reaches as they
  read it. `table.rs`: tables, legends and note blocks. `titleblock.rs`: title blocks. `symbol_set.rs`: plan symbols
  loaded on demand (`data/iec-60617-symbols.json`). `browser.rs`, `printset.rs`: the browser's organization, print sets. `cad.rs`: the drawings a
  project holds. `link.rs`: what a link is. `view3d.rs`: elements' solids; `view3d/again.rs`: which of them an edit reaches. `favorites.rs`, `shortcuts.rs`.

Test: `cargo verify model`, with part of a module's name to filter.
