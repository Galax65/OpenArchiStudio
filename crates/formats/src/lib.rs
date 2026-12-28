//! The files and pictures read and written without a model: point clouds, DXF, OpenStreetMap, placed PDFs, textures, fonts,
//! spreadsheets, STEP, and what reading a file may take of memory.
//!
//! A crate of [the core](../../core/CLAUDE.md), which has all of it under its own name: use `openarchistudio_core`.

pub use openarchistudio_geometry::curve_struct;
pub use openarchistudio_geometry::{
    bcf, chain, commands, csg, curves, dims, font, geom, ids, language, oracles, polyhedron, progress, render, shared, skeleton, sketch,
    triangulation, units, view3d, walls,
};
pub mod cloud;
pub mod crs;
pub mod dxf;
pub mod export;
pub mod geo;
pub mod graphics;
pub mod map;
pub mod memory;
pub mod mesh_in;
pub mod model;
pub mod object;
pub mod ods;
pub mod odt;
pub mod osm;
pub mod pdf_in;
pub mod pen;
pub mod places;
pub mod project_file;
pub mod step;
pub mod survey;
pub mod text;
pub mod texture;
pub mod world;
pub mod xlsx;
