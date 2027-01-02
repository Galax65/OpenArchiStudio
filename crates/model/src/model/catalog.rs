//! New-project attributes. This code never runs as a repair step when reading a file.
use super::{BuildingMaterial, CeilingType, FloorType, Function, Language, Layer, Material, Model, Pattern, RoofType, WallType};
use crate::fills::{FillPattern, FilledRegionType, HatchLine, Target};
use crate::geom::P2;
use crate::lines::{LinePattern, LineStyle, Segment};
use crate::pen::Pen;
use crate::texture::{FinishTile, Kind, Texture};
use openarchistudio_i18n::msg;

mod more;

pub(super) fn install(m: &mut Model, lang: Language) {
    for (name, code, priority) in [("Concrete", "BM-01", 800), ("Brick", "BM-02", 600), ("Insulation", "BM-03", 200)] {
        let finish = lang.word(name);
        if let Some(mut material) = m.materials.get(finish).cloned() {
            material.building = Some(BuildingMaterial { priority, code: code.into(), ..BuildingMaterial::new(finish.into()) });
            m.materials.insert(format!("{finish} · {code}"), material);
        }
    }
    lines(m, lang);
    fills(m, lang);
    surfaces(m, lang);
    constructions(m, lang);
    more::install(m, lang);
}

fn lines(m: &mut Model, lang: Language) {
    use Segment::{Dash as D, Dot, Offset, Space as S, Wave, Zigzag};
    for (name, segments, pen) in [
        (msg!("Survey boundary"), vec![D(11.), S(1.5), Dot, S(1.5), Dot, S(1.5)], Pen::PROJECTION),
        (msg!("Demolition trace"), vec![D(4.), S(1.), D(1.), S(1.)], Pen::PROJECTION),
        (msg!("Projection above"), vec![D(6.), S(1.), D(1.), S(1.), D(1.), S(1.)], Pen::FINE),
        (msg!("Concealed seam"), vec![D(0.8), S(0.6)], Pen::FINE),
        (msg!("Setting out"), vec![D(16.), S(2.), Dot, S(2.)], Pen::FINE),
        (msg!("Break mark"), vec![D(7.), Zigzag { length: 4., frequency: 1., amplitude: 1.4 }, D(7.)], Pen::FINE),
        (msg!("Flexible joint"), vec![Wave { length: 8., frequency: 2., amplitude: 0.8 }], Pen::FINE),
        (msg!("Double seam"), vec![Offset { length: 6., count: 2, distance: 0.8 }], Pen::FINE),
        (msg!("Waterproofing line"), vec![D(4.), Wave { length: 4., frequency: 1., amplitude: 0.7 }], Pen::PROJECTION),
        (msg!("Insulation edge"), vec![Zigzag { length: 6., frequency: 3., amplitude: 1.2 }], Pen::FINE),
    ] {
        let key = lang.word(name).to_owned();
        m.line_patterns.insert(key.clone(), LinePattern::paper(segments));
        m.line_styles.insert(key.clone(), LineStyle { pen, pattern: Some(key), color: [0; 3] });
    }
}

const CAST: &str = msg!("Concrete · aggregate");
const CLAY: &str = msg!("Masonry · ceramic");
const CELL: &str = msg!("Masonry · cellular");
const BEDS: &str = msg!("Stone · bedding");
const STEEL: &str = msg!("Metal · fine section");
const SHEET: &str = msg!("Board · laminated");
const WOOD: &str = msg!("Timber · cross section");
const WOOL: &str = msg!("Insulation · fibre");
const FOAM: &str = msg!("Insulation · foam");
const GLASS: &str = msg!("Glass · highlights");
const RENDER: &str = msg!("Render · fine grain");
const BOND: &str = msg!("Running bond 260 × 75");
const PLANK: &str = msg!("Board courses 150");
const PAVER: &str = msg!("Pavers 600 × 300");
const GRID: &str = msg!("Tile 600 × 600");

fn fills(m: &mut Model, lang: Language) {
    let line = HatchLine::simple;
    let offset = |angle, spacing, y| HatchLine { origin: P2(0., y), ..line(angle, spacing) };
    let dash = |angle, spacing, shift, on, off: f64| HatchLine { shift, dashes: vec![on, -off], ..line(angle, spacing) };
    let bond = |w: f64, h: f64| vec![line(0., h), dash(90., w / 2., h, h, h)];
    let drafting = |lines| FillPattern { lines, ..Default::default() };
    let model = |lines| FillPattern { lines, target: Target::Model, ..Default::default() };
    let tone = |v| FillPattern { coverage: Some(v), ..Default::default() };
    for (name, pattern) in [
        (CAST, drafting(vec![dash(18., 2.8, 1.4, 0.65, 3.2), dash(117., 3.1, 0.6, 0.5, 2.1), dash(0., 1.5, 0.8, 0., 1.7)])),
        (CLAY, drafting(vec![line(45., 3.), offset(45., 3., 1.)])),
        (CELL, drafting(vec![line(45., 3.), dash(135., 2., 1., 0., 1.)])),
        (STEEL, drafting(vec![line(45., 0.75)])),
        (SHEET, drafting(vec![line(0., 2.5), offset(0., 2.5, 0.65), dash(90., 2.5, 0., 0.65, 1.85)])),
        (WOOD, drafting(vec![line(30., 2.5), dash(150., 2.5, 1.2, 1., 1.5)])),
        (WOOL, drafting(vec![dash(60., 1.5, 0.8, 1.5, 0.8), dash(120., 1.5, 0.8, 1.5, 0.8)])),
        (FOAM, drafting(vec![dash(0., 1., 0.5, 0., 1.), line(135., 3.5)])),
        (GLASS, drafting(vec![line(60., 5.), offset(60., 5., 1.2), offset(60., 5., 2.4)])),
        (RENDER, drafting(vec![dash(0., 0.7, 0.4, 0., 0.8)])),
        (msg!("Soil · bands"), drafting(vec![dash(0., 1., 1.5, 2.5, 1.5), dash(90., 4., 1., 0.8, 3.2)])),
        (BEDS, drafting(vec![line(0., 3.), dash(0., 1.5, 1.8, 1., 1.5)])),
        (msg!("Tone 10%"), tone(0.1)),
        (msg!("Tone 25%"), tone(0.25)),
        (msg!("Tone 50%"), tone(0.5)),
        (msg!("Tone 75%"), tone(0.75)),
        (BOND, model(bond(260., 75.))),
        (PLANK, model(vec![line(0., 150.)])),
        (PAVER, model(bond(600., 300.))),
        (GRID, model(vec![line(0., 600.), line(90., 600.)])),
        (msg!("Blockwork 600 × 250"), model(bond(600., 250.))),
        (msg!("Decking 120"), model(vec![line(90., 120.), HatchLine { origin: P2(5., 0.), ..line(90., 120.) }])),
        (msg!("Facade panels 1200 × 600"), model(vec![line(0., 600.), line(90., 1200.)])),
        (msg!("Standing seams 500"), model(vec![line(90., 500.), HatchLine { origin: P2(16., 0.), ..line(90., 500.) }])),
    ] {
        let key = lang.word(name).to_owned();
        m.fill_patterns.insert(key.clone(), pattern);
        m.region_types.insert(key.clone(), FilledRegionType { foreground: Some(key), ..Default::default() });
    }
}

const CLINKER: &str = msg!("Brick · kiln red");
const BIRCH: &str = msg!("Wood · birch plywood");
const OAK: &str = msg!("Wood · honey oak boards");
const WALNUT: &str = msg!("Wood · smoked walnut boards");
const ASH: &str = msg!("Wood · whitewashed ash boards");
const TERRAZZO: &str = msg!("Stone · almond terrazzo");
const PALE: &str = msg!("Concrete · pale cast");
const CHALK: &str = msg!("Plaster · chalk");
const ZINC: &str = msg!("Metal · blue zinc");
const SLATE: &str = msg!("Roofing · graphite");
const SEA: &str = msg!("Ceramic · sea mist");

fn surfaces(m: &mut Model, lang: Language) {
    use FinishTile::*;
    // Real repeat in millimetres. A plan uses vector joints, the 3D view uses the full tile.
    for (name, tile, size, color, surface) in [
        (CLINKER, Clinker01, [1040., 1050.], [168, 79, 49], Some(BOND)),
        (BIRCH, Birch01, [1220., 1220.], [238, 203, 151], None),
        (OAK, Oak01, [1800., 1200.], [196, 134, 71], Some(PLANK)),
        (WALNUT, Walnut01, [1800., 1200.], [78, 47, 31], Some(PLANK)),
        (ASH, Ash01, [1800., 1200.], [217, 210, 204], Some(PLANK)),
        (TERRAZZO, Terrazzo01, [900., 900.], [201, 185, 163], None),
    ] {
        let image = tile.id().to_owned();
        m.images.insert(image.clone(), tile.picture().clone());
        let texture = Texture { image, size, ..Texture::new(Kind::Image) };
        let surface_pattern = surface.map(|key| lang.word(key).to_owned());
        m.materials.insert(lang.word(name).into(), Material { color, texture: Some(texture), surface_pattern, ..Default::default() });
    }
    use Kind::{Block, Boards, Brick, Concrete, Fabric, Metal, Plaster, Roof, Tile};
    for (name, color, texture, surface, transparency) in [
        (PALE, [209, 207, 199], Some(Concrete), None, 0),
        (msg!("Concrete · basalt"), [99, 101, 103], Some(Concrete), None, 0),
        (msg!("Brick · sand buff"), [202, 166, 121], Some(Brick), Some("Brick 225 x 75"), 0),
        (msg!("Brick · iron blue"), [83, 79, 80], Some(Brick), Some("Brick 225 x 75"), 0),
        (CHALK, [241, 239, 231], Some(Plaster), None, 0),
        (msg!("Plaster · thyme"), [158, 169, 143], Some(Plaster), None, 0),
        (msg!("Plaster · rose clay"), [199, 144, 121], Some(Plaster), None, 0),
        (msg!("Plaster · storm"), [72, 90, 105], Some(Plaster), None, 0),
        (ZINC, [128, 147, 153], Some(Metal), None, 0),
        (msg!("Metal · patinated copper"), [74, 131, 117], Some(Metal), None, 0),
        (msg!("Metal · warm brass"), [183, 143, 78], Some(Metal), None, 0),
        (msg!("Metal · dark bronze"), [96, 78, 59], Some(Metal), None, 0),
        (msg!("Metal · powder black"), [42, 43, 47], Some(Metal), None, 0),
        (SLATE, [65, 70, 78], Some(Roof), None, 0),
        (SEA, [147, 184, 179], Some(Tile), Some(GRID), 0),
        (msg!("Ceramic · ink"), [45, 62, 81], Some(Tile), Some(GRID), 0),
        (msg!("Stone · dune paving"), [191, 177, 150], Some(Block), Some(PAVER), 0),
        (msg!("Wood · charred battens"), [62, 55, 50], Some(Boards), Some(PLANK), 0),
        (msg!("Fabric · flax"), [202, 189, 166], Some(Fabric), None, 0),
        (msg!("Glass · bottle green"), [71, 127, 117], None, None, 60),
        (msg!("Glass · amber"), [186, 138, 88], None, None, 54),
        (msg!("Glass · opal"), [220, 233, 235], None, None, 28),
    ] {
        let surface_pattern = surface.map(|key| lang.word(key).to_owned());
        let mut texture = texture.map(Texture::new);
        if let Some(tx) = &mut texture {
            match surface {
                Some(GRID) => tx.size = [2400., 2400.],
                Some(PLANK | PAVER) => tx.size = [1200., 1200.],
                _ => {}
            }
        }
        m.materials.insert(lang.word(name).into(), Material { color, texture, surface_pattern, transparency, ..Default::default() });
    }
}

fn constructions(m: &mut Model, lang: Language) {
    use Function::{Finish, Membrane, Structure, Substrate, Thermal};
    use Pattern::{Concrete, Crosshatch, Diagonal, Horizontal, Insulation, Solid};
    // Keep the construction identity independent of its surface. Masses are the
    // existing editable estimating defaults, never inferred from the colour.
    let mut keys = std::collections::BTreeMap::new();
    for (code, name, priority, finish, cut, fill, stock) in [
        ("RC-10", msg!("Concrete · reinforced"), 850, PALE, Concrete, Some(CAST), "Concrete"),
        ("RC-20", msg!("Concrete · precast"), 820, PALE, Concrete, Some(CAST), "Concrete"),
        ("MS-10", msg!("Masonry · facing brick"), 530, CLINKER, Pattern::Brick, Some(CLAY), "Brick"),
        ("MS-20", msg!("Masonry · hollow block"), 620, "Concrete block", Crosshatch, Some(CELL), "Concrete block"),
        ("MS-30", msg!("Masonry · load-bearing brick"), 670, CLINKER, Pattern::Brick, Some(CLAY), "Brick"),
        ("WD-10", msg!("Timber · structural"), 710, "Timber", Diagonal, Some(WOOD), "Timber"),
        ("WD-20", msg!("Timber · laminated panel"), 690, BIRCH, Horizontal, Some(SHEET), "Timber"),
        ("MT-10", msg!("Metal · structural steel"), 940, "Metal", Solid, Some(STEEL), "Metal"),
        ("MT-20", msg!("Metal · zinc-coated sheet"), 410, ZINC, Solid, Some(STEEL), "Metal"),
        ("IN-10", msg!("Insulation · mineral wool"), 190, "Insulation", Insulation, Some(WOOL), "Insulation"),
        ("IN-20", msg!("Insulation · rigid foam"), 240, "Insulation", Insulation, Some(FOAM), "Insulation"),
        ("IN-30", msg!("Insulation · acoustic mat"), 160, "Insulation", Insulation, Some(WOOL), "Insulation"),
        ("BD-10", msg!("Lining · gypsum core"), 340, CHALK, Diagonal, Some(SHEET), "Gypsum board"),
        ("BD-20", msg!("Lining · plywood"), 390, BIRCH, Horizontal, Some(SHEET), ""),
        ("BD-30", msg!("Lining · strand board"), 430, "OSB", Diagonal, Some(WOOD), ""),
        ("MB-10", msg!("Membrane · vapour control"), 90, "Membrane", Solid, None, "Membrane"),
        ("MB-20", msg!("Membrane · waterproof"), 110, "Membrane", Solid, None, "Membrane"),
        ("GL-10", msg!("Glazing · clear pane"), 450, "Glass", Diagonal, Some(GLASS), "Glass"),
        ("FN-10", msg!("Finish · lime plaster"), 280, CHALK, Diagonal, Some(RENDER), "Plaster"),
        ("FN-20", msg!("Finish · cement screed"), 470, "Screed", Concrete, Some(CAST), "Screed"),
        ("FN-30", msg!("Finish · oak parquet"), 310, OAK, Diagonal, Some(WOOD), "Wood"),
        ("FN-40", msg!("Finish · ceramic facing"), 320, SEA, Solid, Some(CLAY), "Ceramic tile"),
        ("FN-50", msg!("Finish · terrazzo"), 330, TERRAZZO, Concrete, Some(CAST), ""),
        ("FN-60", msg!("Finish · roof tile"), 350, SLATE, Solid, Some(CLAY), "Roof tiles"),
    ] {
        let surface = lang.word(finish);
        let building = BuildingMaterial { code: code.into(), priority, ..BuildingMaterial::new(surface.into()) };
        let key = format!("{} · {code}", lang.word(name));
        let mut mat = Material { building: Some(building), cut, cut_pattern: fill.map(|s| lang.word(s).into()), ..Default::default() };
        if let Some(base) = m.materials.get(lang.word(stock)) {
            mat.density = base.density;
            mat.mass_per_m2 = base.mass_per_m2;
        }
        mat.follow_finish(&m.materials[surface]);
        m.materials.insert(key.clone(), mat);
        keys.insert(code, key);
    }

    // Wall layers run from outside in. Horizontal assemblies run from the top down.
    let layer = |function, code: &str, thickness| Layer { function, material: keys[code].clone(), thickness, ..Default::default() };
    let total = |layers: &[Layer]| layers.iter().map(|l| l.thickness).sum::<f64>();
    for (name, layers) in [
        (
            msg!("Wall · brick facing on concrete"),
            vec![layer(Finish, "MS-10", 120.), layer(Thermal, "IN-10", 120.), layer(Structure, "RC-10", 180.), layer(Finish, "FN-10", 15.)],
        ),
        (
            msg!("Wall · rendered block"),
            vec![layer(Finish, "FN-10", 10.), layer(Thermal, "IN-20", 100.), layer(Structure, "MS-20", 250.), layer(Finish, "FN-10", 15.)],
        ),
        (
            msg!("Wall · solid brick partition"),
            vec![layer(Finish, "FN-10", 15.), layer(Structure, "MS-30", 120.), layer(Finish, "FN-10", 15.)],
        ),
        (
            msg!("Wall · timber panel"),
            vec![
                layer(Finish, "MT-20", 1.),
                layer(Substrate, "BD-30", 12.),
                layer(Thermal, "IN-10", 160.),
                layer(Membrane, "MB-10", 0.),
                layer(Structure, "WD-20", 100.),
                layer(Finish, "BD-10", 12.5),
            ],
        ),
        (
            msg!("Wall · acoustic lining"),
            vec![
                layer(Finish, "BD-10", 12.5),
                layer(Substrate, "BD-10", 12.5),
                layer(Thermal, "IN-30", 50.),
                layer(Structure, "RC-20", 160.),
                layer(Finish, "FN-10", 15.),
            ],
        ),
    ] {
        m.types.wall.insert(
            lang.word(name).into(),
            WallType { thickness: total(&layers), layers, curtain: None, framing: None, wall_section: None },
        );
    }
    for (name, layers) in [
        (
            msg!("Slab · floating parquet"),
            vec![
                layer(Finish, "FN-30", 15.),
                layer(Substrate, "FN-20", 55.),
                layer(Thermal, "IN-30", 30.),
                layer(Structure, "RC-10", 200.),
            ],
        ),
        (
            msg!("Slab · wet room"),
            vec![
                layer(Finish, "FN-40", 10.),
                layer(Membrane, "MB-20", 0.),
                layer(Substrate, "FN-20", 50.),
                layer(Structure, "RC-20", 180.),
            ],
        ),
        (
            msg!("Slab · terrazzo on grade"),
            vec![
                layer(Finish, "FN-50", 25.),
                layer(Substrate, "FN-20", 45.),
                layer(Structure, "RC-10", 180.),
                layer(Membrane, "MB-20", 0.),
                layer(Thermal, "IN-20", 120.),
            ],
        ),
        (
            msg!("Slab · timber deck"),
            vec![
                layer(Finish, "FN-30", 18.),
                layer(Substrate, "BD-20", 20.),
                layer(Structure, "WD-20", 140.),
                layer(Finish, "BD-10", 12.5),
            ],
        ),
    ] {
        m.types.floor.insert(lang.word(name).into(), FloorType { thickness: total(&layers), layers, ..Default::default() });
    }
    for (name, layers) in [
        (
            msg!("Roof · warm flat roof"),
            vec![
                layer(Membrane, "MB-20", 4.),
                layer(Thermal, "IN-20", 180.),
                layer(Membrane, "MB-10", 0.),
                layer(Structure, "RC-10", 180.),
            ],
        ),
        (
            msg!("Roof · tiled timber"),
            vec![
                layer(Finish, "FN-60", 20.),
                layer(Membrane, "MB-20", 0.),
                layer(Substrate, "BD-30", 18.),
                layer(Structure, "WD-10", 150.),
                layer(Thermal, "IN-10", 100.),
                layer(Membrane, "MB-10", 0.),
                layer(Finish, "BD-10", 12.5),
            ],
        ),
    ] {
        m.types.roof.insert(lang.word(name).into(), RoofType { thickness: total(&layers), layers, framing: None });
    }
    let layers = vec![layer(Thermal, "IN-30", 50.), layer(Substrate, "BD-10", 12.5), layer(Finish, "BD-20", 12.)];
    m.types
        .ceiling
        .insert(lang.word(msg!("Suspended ceiling · birch")).into(), CeilingType { thickness: total(&layers), layers, grid: 0. });
}

/// Says what each of the catalogue's building materials is for, as its name begins (`Concrete · reinforced · RC-10`): the
/// windows list them by it.
pub(super) fn classify(m: &mut Model) {
    for (name, mat) in m.materials.iter_mut() {
        let Some(b) = mat.building.as_mut().filter(|b| b.classification.is_empty()) else { continue };
        let plain = name.strip_suffix(b.code.as_str()).and_then(|n| n.strip_suffix(" · "));
        if let Some((what, _)) = plain.and_then(|n| n.split_once(" · ")) {
            b.classification = what.into();
        }
    }
}
