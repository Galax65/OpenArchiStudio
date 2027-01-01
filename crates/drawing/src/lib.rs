//! A model drawn: plans, sections and elevations, sheets and their PDF, details, and the 3D scene with its pictures and picking.
//!
//! A crate of [the core](../../core/CLAUDE.md), which has all of it under its own name: use `openarchistudio_core`.

pub use openarchistudio_model::curve_struct;
pub use openarchistudio_model::{
    adaptive, align, assets, background_grid, bath, bcf, bounds, browser, building_demand, cad, carrier_fill, chain, classification,
    clipboard, cloud, codes, commands, component_geometry, conduit, constraints, contour, coordinates, crs, csg, curtain, curves, demand,
    derived, dims, display_order, doors, dps, dr, drainage, draw, drawing_plane, dxf, electrical, elevation, elevation_types, entrance,
    export, falls, favorites, files, fills, fixtures, font, framing, geo, geom, glue, grids, groups, headings, hosting, hydrant, ids,
    import, imported, inquiry, language, lenient, library, loads, map, massing, materials, memory, mesh_in, model, model_options, morphs,
    nbr5410, network, ods, odt, oracles, osm, paint, panel_schedule, parameters, pat, pdf_in, pen, phasing, places, plumbing, polyhedron,
    printset, profiles, progress, project_file, project_info, project_layers, publish, quantities, railings, ral, ramps, rebar,
    rebar_detail, reinforce, renovation, reservoir, roof_joints, rooms, runs, scale, schedule, scope_box, selection, selection_groups,
    shared, shared_parameters, shell, shells, shortcuts, site, skeleton, sketch, snap, solid_cuts, solid_operations, spots, stairs,
    standard_colors, standards, steel, step, storm, styles, sun, surround, survey, symbol_set, takeoff, text, texture, timber, transfer,
    triangulation, units, view_range, wall_section, walls, wand, water, workplane, world, xlsx,
};
pub mod alignment;
pub mod dims3d;
pub mod gltf;
pub mod graphic_overrides;
pub mod graphics;
pub mod handles;
pub mod ifc;
pub mod lines;
pub mod link;
pub mod object;
pub mod orient;
pub mod pdf;
pub mod pen_sets;
pub mod render;
pub mod sheet;
pub mod table;
pub mod title_starters;
pub mod titleblock;
pub mod triad;
pub mod underlay;
pub mod view3d;
