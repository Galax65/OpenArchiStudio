# Morphs

A morph (`Element::Morph`, `crates/model/src/morphs.rs`) is a body of any shape, made of flat faces and edited by its faces, edges and
points: Archicad's Morph. It is an element of its own, with a building material and a surface, never an object of the library.

## What it holds

- `body` (`polyhedron.rs`): `points`; `faces`, each a ring of point numbers, counter-clockwise from outside, with its holes and, where it
  differs from the morph's, a `finish` of its own; `edges`, only those that are `soft` (drawn as part of a smooth surface: no line) or
  `hidden`. A body that closes is a solid; one that doesn't is a skin, with an area and no volume.
- `level`, `offset`, `at` and `angle` stand it. Its body is in its own axes, so moving it changes no point.
- `material`: the building material, which a cut fills and a schedule counts. `surface`: a material its faces show in place of that
  one's. `shadow`: whether it casts (`auto`: a solid does) and receives.
- `solid_cuts`: elements whose bodies are cut out of it, as a wall's are.

A plan draws it as `layers {ids, symbol: {display}}` says: `projected_overhead` (the default: cut, below and, dashed, above),
`projected`, `cut`, `outlines` (its silhouette from above, uncut) or `overhead`. A section cuts it in its material; the 3D view draws its
hard edges.

## Commands

- `morph`: an outline raised (or left a flat face), a profile turned (about its own axis, or about a line of the plan, `axis`), a body
  given whole, or triangles, those in one plane made one face. `morph_of` and `morph_edited` give a front end what `morph` and
  `edit_morph` would make, to show before the click.
- `morph_from`: a morph of each element named, in the materials it shows. The elements go, unless `keep`.
- `edit_morph`: what is done to faces, edges and points (`MORPH_ACTIONS`); `morph_body` lists them with their numbers, which an edit may
  change.
- `edit_contour`: the same from a plan. What stands over a point of the plan is one node of it there, and what stands over a line one
  edge (`morphs/plan.rs`): moved, rounded, cut, bent and given nodes as a slab's outline is.
- `modify`, `move`, `rotate`, `mirror`, `copy`, `scale_elements`, `solid_operation` take it as they take the rest.

## In the window

- **The Morph tool** (`crates/ui-egui/src/morph.rs`; Design > Morph, the toolbox): Polygon, Rectangle, Rotated rectangle and Revolved, with
  a height (0 leaves a flat face) or an angle and a building material on its Options Bar. It draws in a plan, and in the 3D view on the
  level face clicked. A Revolved outline ends with Enter, or closed by its first corner; two clicks more are the line it turns about.
- **In a plan** the action panel edits it by its nodes and edges ([the desktop](desktop.md#the-action-panel)).
- **In the 3D view** (`crates/ui-egui/src/orbit/morphs.rs`) the panel comes up by a face, an edge or a point of the morph selected. A face
  is pushed, moved, offset, bulged, carried along a line, drawn on, removed, or given a surface; an edge moved, rounded, cut, curved, given
  a node, made hard, soft or hidden; a point moved or removed. The first click begins, the pointer or a number typed says how much, the
  second ends it. Shift keeps a move to one axis; a corner of the model near the pointer is taken; F goes through the panel's edits. The
  line of a tube, or on a face, takes a click for each point and ends with Enter.
- **Design > Modify Morph**, and the right-click menu: Convert Selection to Morph, Smooth and Merge Faces, Check and Solidify, Cover with
  Faces, every edge hard, soft or hidden, and the union, the difference and the intersection of the morphs selected, the first of them kept.
- Properties: where it stands, its material and surface, shadows, and what it measures; Floor plan display in the Info Box.

## The body

`crates/geometry/src/polyhedron.rs` and its parts. `flat.rs`: triangles into faces, faces in one plane into one, a face parted by lines.
`ears.rs`: a face with holes in triangles. `build.rs`: outlines raised and profiles turned. `edit.rs`: push, sweep, bulge, offset, curve,
fillet, solid operations. `seen.rs`: what a plan and a section show.

An edit leaves each face flat: one whose corners no longer lie in a plane is parted along its shortest lines, soft between the parts.
Every edit ends in the same check (`sound`), so what it can't make is an error, never a broken body.

## Archicad and IFC

`crates/archicad/src/solids.rs` reads a PLN's morphs: points, edges (hard or soft), faces with holes, each face's surface, the building
material, the plan's pen and display. IFC4 has no morph class: one goes out as an IfcBuildingElementProxy with ObjectType `Morph`.

Tests: `polyhedron/tests.rs` (geometry), `core-tests/tests/building/morph_tests.rs` (commands, plans, sections, schedules, IFC),
`ui-egui/src/tests/morphs.rs` (the tool, the panels, the menu).
