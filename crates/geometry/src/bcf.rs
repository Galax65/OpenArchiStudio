//! What `bcf` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

use crate::view3d::P3;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Xyz {
    #[serde(rename = "X")]
    x: f64,
    #[serde(rename = "Y")]
    y: f64,
    #[serde(rename = "Z")]
    z: f64,
}

impl From<Xyz> for P3 {
    fn from(p: Xyz) -> P3 {
        [p.x, p.y, p.z]
    }
}
