//! What the rest of the core stands on: ids and GUIDs, units, languages, lettering, and geometry in plan and in space. Nothing here
//! knows what an object or a building is.
//!
//! A crate of [the core](../../core/CLAUDE.md), which has all of it under its own name: use `openarchistudio_core`.

// The features every build shares (crates/features).
#[cfg(feature = "oracles")]
use openarchistudio_features as _;

pub mod bcf;
pub mod chain;
pub mod commands;
pub mod csg;
pub mod curves;
pub mod dims;
pub mod font;
pub mod geom;
pub mod ids;
pub mod language;
pub mod memory;
pub mod model;
pub mod oracles;
pub mod polyhedron;
pub mod progress;
pub mod render;
pub mod shared;
pub mod skeleton;
pub mod sketch;
pub mod triangulation;
pub mod units;
pub mod view3d;
pub mod walls;
