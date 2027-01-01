//! More of the starter catalogue's building materials, and what the table in `data/material-properties.json` says of them all.
use super::{CAST, CELL, CLAY, FOAM, GLASS, PALE, RENDER, SHEET, SLATE, STEEL, WOOD, WOOL};
use crate::model::{BuildingMaterial, Language, Material, Model, Pattern};
use crate::texture::{Kind, Texture};
use openarchistudio_i18n::msg;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

const BRUSHED: &str = msg!("Metal · brushed steel");
const MILL: &str = msg!("Metal · pale aluminium");
const STONE: &str = msg!("Stone · honed sand");
const FIBRE: &str = msg!("Panel · raw fibre");
const CEMENT: &str = msg!("Panel · grey cement");
const ROSE: &str = msg!("Foam · pale rose");
const BITUMEN: &str = msg!("Roofing · bitumen");
const BEDS: &str = "Stone · bedding";

const SURFACES: [(&str, [u8; 3], Option<Kind>); 7] = [
    (BRUSHED, [124, 130, 138], Some(Kind::Metal)),
    (MILL, [202, 206, 210], Some(Kind::Metal)),
    (STONE, [200, 186, 160], Some(Kind::Block)),
    (FIBRE, [206, 182, 142], None),
    (CEMENT, [172, 174, 170], Some(Kind::Plaster)),
    (ROSE, [238, 206, 196], None),
    (BITUMEN, [50, 50, 54], None),
];

/// Code, name, priority, surface, cut, the cut's fill, and the name a takeoff weighs it by where the table has no row for it.
type Entry = (&'static str, &'static str, u16, &'static str, Pattern, Option<&'static str>, &'static str);

const ENTRIES: [Entry; 28] = [
    ("MT-30", msg!("Metal · stainless steel"), 930, BRUSHED, Pattern::Solid, Some(STEEL), ""),
    ("MT-40", msg!("Metal · aluminium"), 920, MILL, Pattern::Solid, Some(STEEL), ""),
    ("MT-50", msg!("Metal · copper sheet"), 405, "Copper", Pattern::Solid, Some(STEEL), "Copper"),
    ("RC-30", msg!("Concrete · medium density"), 780, PALE, Pattern::Concrete, Some(CAST), ""),
    ("RC-40", msg!("Concrete · aerated slab"), 760, PALE, Pattern::Concrete, Some(CELL), ""),
    ("MS-40", msg!("Masonry · sandstone"), 665, STONE, Pattern::Diagonal, Some(BEDS), ""),
    ("MS-50", msg!("Masonry · limestone"), 660, STONE, Pattern::Diagonal, Some(BEDS), ""),
    ("MS-60", msg!("Masonry · lightweight block"), 610, "Concrete block", Pattern::Crosshatch, Some(CELL), ""),
    ("MS-70", msg!("Masonry · aerated block"), 580, PALE, Pattern::Crosshatch, Some(CELL), ""),
    ("MS-80", msg!("Masonry · mortar"), 560, PALE, Pattern::Concrete, Some(RENDER), ""),
    ("GL-20", msg!("Glazing · insulating unit"), 445, "Glass", Pattern::Diagonal, Some(GLASS), ""),
    ("WD-30", msg!("Timber · hardwood"), 705, "Wood", Pattern::Diagonal, Some(WOOD), ""),
    ("BD-40", msg!("Lining · chipboard"), 385, FIBRE, Pattern::Diagonal, Some(WOOD), ""),
    ("BD-50", msg!("Lining · fibre cement"), 375, CEMENT, Pattern::Diagonal, Some(SHEET), ""),
    ("BD-60", msg!("Lining · fibreboard"), 365, FIBRE, Pattern::Diagonal, Some(SHEET), ""),
    ("BD-70", msg!("Lining · wood wool slab"), 355, FIBRE, Pattern::Diagonal, Some(WOOL), ""),
    ("IN-40", msg!("Insulation · extruded polystyrene"), 235, ROSE, Pattern::Insulation, Some(FOAM), "xps"),
    ("IN-50", msg!("Insulation · expanded polystyrene"), 230, ROSE, Pattern::Insulation, Some(FOAM), ""),
    ("IN-60", msg!("Insulation · polyurethane board"), 225, ROSE, Pattern::Insulation, Some(FOAM), ""),
    ("IN-70", msg!("Insulation · phenolic board"), 220, ROSE, Pattern::Insulation, Some(FOAM), ""),
    ("FN-11", msg!("Finish · dense plaster"), 285, "Plaster", Pattern::Diagonal, Some(RENDER), ""),
    ("FN-12", msg!("Finish · lightweight plaster"), 282, "Plaster", Pattern::Diagonal, Some(RENDER), ""),
    ("FN-13", msg!("Finish · external render"), 290, "Plaster", Pattern::Diagonal, Some(RENDER), ""),
    ("FN-61", msg!("Finish · concrete roof tile"), 345, SLATE, Pattern::Solid, Some(CLAY), ""),
    ("FN-70", msg!("Finish · asphalt"), 335, BITUMEN, Pattern::Solid, None, ""),
    ("FN-80", msg!("Finish · stone chippings"), 300, STONE, Pattern::Concrete, Some(CAST), ""),
    ("MB-30", msg!("Membrane · bituminous"), 105, BITUMEN, Pattern::Solid, None, ""),
    ("MB-40", msg!("Membrane · breather"), 95, "Membrane", Pattern::Solid, None, ""),
];

#[derive(Deserialize)]
struct Properties {
    density: f64,
    conductivity: f64,
}

#[derive(Default, Deserialize)]
struct Table {
    materials: BTreeMap<String, Properties>,
}

/// Densities and conductivities by code, with their source. A test holds the file to being read whole.
fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| serde_json::from_str(include_str!("../../../data/material-properties.json")).unwrap_or_default())
}

pub(super) fn install(m: &mut Model, lang: Language) {
    for (name, color, texture) in SURFACES {
        m.materials.insert(lang.word(name).into(), Material { color, texture: texture.map(Texture::new), ..Default::default() });
    }
    for (code, name, priority, finish, cut, fill, stock) in ENTRIES {
        let surface = lang.word(finish);
        let Some(look) = m.materials.get(surface) else { continue };
        let building = BuildingMaterial { code: code.into(), priority, ..BuildingMaterial::new(surface.into()) };
        let mut mat = Material { building: Some(building), cut, cut_pattern: fill.map(|s| lang.word(s).into()), ..Default::default() };
        mat.follow_finish(look);
        if let Some(known) = table().materials.get(code) {
            mat.density = known.density;
        } else if !stock.is_empty() {
            let mass = crate::takeoff::density_of(stock);
            (mat.density, mat.mass_per_m2) = (mass.density, mass.per_area);
        }
        m.materials.insert(format!("{} · {code}", lang.word(name)), mat);
    }
    // The conductivities of the whole catalogue. The masses of the other materials stay the takeoff's estimating defaults.
    for mat in m.materials.values_mut() {
        if let Some(b) = &mut mat.building
            && let Some(known) = table().materials.get(&b.code)
        {
            b.conductivity = known.conductivity;
        }
    }
}
