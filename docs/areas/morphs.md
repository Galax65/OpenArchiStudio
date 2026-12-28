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

A plan draws it as `layers {ids, symbol: {display}}` says: `projected_with_overhead` (the default: cut, below and, dashed, above),
`projected`, `cut`, `outlines` (its silhouette from above, uncut) or `overhead`. A section cuts it in its material; the 3D view draws its
hard edges.

## Commands

- `morph`: an outline raised (or left a flat face), a profile turned, a body given whole, or triangles, those in one plane made one face.
- `morph_from`: a morph of each element named, in the materials it shows. The elements go, unless `keep`.
- `edit_morph`: what is done to faces, edges and points (`MORPH_ACTIONS`); `morph_body` lists them with their numbers, which an edit may
  change.
- `edit_contour`: the same from a plan. What stands over a point of the plan is one node of it there, and what stands over a line one
  edge (`morphs/plan.rs`): moved, rounded, cut, bent and given nodes as a slab's outline is.
- `modify`, `move`, `rotate`, `mirror`, `copy`, `scale_elements`, `solid_operation` take it as they take the rest.

## The body

`crates/geometry/src/polyhedron.rs` and its parts. `flat.rs`: triangles into faces, faces in one plane into one, a face parted by lines.
`ears.rs`: a face with holes in triangles. `build.rs`: outlines raised and profiles turned. `edit.rs`: push, sweep, bulge, offset, curve,
fillet, solid operations. `seen.rs`: what a plan and a section show.

An edit leaves each face flat: one whose corners no longer lie in a plane is parted along its shortest lines, soft between the parts.
Every edit ends in the same check (`sound`), so what it can't make is an error, never a broken body.

## Archicad and IFC

`crates/archicad/src/solids.rs` reads a PLN's morphs: points, edges (hard or soft), faces with holes, each face's surface, the building
material, the plan's pen and display. IFC4 has no morph class: one goes out as an IfcBuildingElementProxy with ObjectType `Morph`.

Tests: `polyhedron/tests.rs` (geometry), `core-tests/tests/building/morph_tests.rs` (commands, plans, sections, schedules, IFC).
