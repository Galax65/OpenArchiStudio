//! Parametric objects without a building: their formulas, parameters, sketches, constraints, forms and solids, title blocks and
//! adaptive objects, with the fill patterns and line types they draw in.
//!
//! A crate of [the core](../../core/CLAUDE.md), which has all of it under its own name: use `openarchistudio_core`.

pub use openarchistudio_formats::curve_struct;
pub use openarchistudio_formats::{
    bcf, chain, cloud, crs, csg, curves, dims, dxf, export, font, geo, geom, ids, language, map, memory, mesh_in, ods, odt, oracles, osm,
    pdf_in, pen, places, polyhedron, progress, project_file, shared, skeleton, step, survey, text, texture, triangulation, units, world,
    xlsx,
};
pub mod adaptive;
pub mod align;
pub mod bounds;
pub mod clipboard;
pub mod commands;
pub mod curtain;
pub mod fills;
pub mod fixtures;
pub mod graphics;
pub mod hosting;
pub mod ifc;
pub mod inquiry;
pub mod library;
pub mod lines;
pub mod model;
pub mod object;
pub mod pat;
pub mod render;
pub mod sketch;
pub mod snap;
pub mod titleblock;
pub mod view3d;
pub mod walls;
