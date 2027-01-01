//! A model and other programs: IFC written and read, BCF, linked models, inserting from a file, and the export formats.
//!
//! A crate of [the core](../../core/CLAUDE.md), which has all of it under its own name: use `openarchistudio_core`.

pub use openarchistudio_drawing::curve_struct;
pub use openarchistudio_drawing::{
    adaptive, align, alignment, assets, background_grid, bath, bounds, browser, building_demand, cad, carrier_fill, chain, classification,
    clipboard, cloud, codes, component_geometry, conduit, constraints, contour, coordinates, crs, csg, curtain, curves, demand, derived,
    dims, dims3d, display_order, doors, dps, dr, drainage, draw, drawing_plane, dxf, electrical, elevation, elevation_types, entrance,
    falls, favorites, files, fills, fixtures, font, framing, geo, geom, gltf, glue, graphic_overrides, graphics, grids, groups, handles,
    headings, hosting, hydrant, ids, imported, inquiry, language, lenient, library, lines, loads, map, massing, materials, memory, mesh_in,
    model, model_options, morphs, nbr5410, network, ods, odt, oracles, orient, osm, paint, panel_schedule, parameters, pat, pdf, pdf_in,
    pen, pen_sets, phasing, places, plumbing, polyhedron, printset, profiles, progress, project_file, project_info, project_layers,
    publish, quantities, railings, ral, ramps, rebar, rebar_detail, reinforce, render, renovation, reservoir, roof_joints, rooms, runs,
    scale, schedule, scope_box, selection, selection_groups, shared, shared_parameters, sheet, shell, shells, shortcuts, site, skeleton,
    sketch, snap, solid_cuts, solid_operations, spots, stairs, standard_colors, standards, steel, step, storm, styles, sun, surround,
    survey, symbol_set, table, takeoff, text, texture, timber, title_starters, titleblock, transfer, triad, triangulation, underlay, units,
    view_range, view3d, wall_section, walls, wand, water, workplane, world, xlsx,
};
pub mod bcf;
pub mod commands;
pub mod crosscheck;
pub mod export;
pub mod ifc;
pub mod import;
pub mod insert;
pub mod link;
pub mod object;
