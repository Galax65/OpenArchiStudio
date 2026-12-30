//! Project daylight for shaded views and the separate directional light
//! response from analytic fills in a saved axonometry.
use super::{Data, Records};
use openarchistudio_core::{
    geom::P2,
    graphics::Daylight,
    model::{Element, Model},
    view3d::{P3, cross, document::LightSample, dot, unit},
};
use std::collections::BTreeMap;

type Colour = [u8; 3];

/// The project location starts with a local date and time, then longitude
/// and latitude in degrees. Its north is measured from the drawing's +X.
/// Keep the project coordinates local. No projected map system is implied.
pub(super) fn site(v: Data<'_>) -> Option<openarchistudio_core::model::Georeference> {
    use openarchistudio_core::model::Georeference;
    // The later layout drops the inner frame before the place block.
    let at = match v.short(110).ok()? {
        4 if v.short(112).ok()? == 1 && v.int(114).ok()? == 119 => 119,
        5 => 113,
        _ => return None,
    };
    if v.byte(at - 1).ok()? != 0 || v.0.len() < at + 119 {
        return None;
    }
    let origin = [v.number(at + 12).ok()?, v.number(at + 20).ok()?];
    let north = v.number(at + 46).ok()?;
    if north.abs() > 360. {
        return None;
    }
    let site = Georeference {
        origin_wgs84: Some(origin),
        height: v.mm(at + 30).ok()?,
        rotation: (270. - north).rem_euclid(360.) - 180.,
        ..Default::default()
    };
    site.check().ok()?;
    Some(site)
}

#[test]
fn project_location_preserves_the_local_origin_and_turns_north_from_the_drawing_axis() {
    let mut bytes = [0; 238];
    bytes[110..118].copy_from_slice(&[4, 0, 1, 0, 119, 0, 0, 0]);
    for (offset, number) in [(131, -12.75_f64), (139, 34.25), (149, -3.25), (165, 225.)] {
        bytes[offset..offset + 8].copy_from_slice(&number.to_le_bytes());
    }
    let loc = site(Data(&bytes)).unwrap();
    assert!(loc.crs.is_empty());
    assert_eq!(loc.origin_wgs84, Some([-12.75, 34.25]));
    assert_eq!((loc.height, loc.rotation), (-3250., -135.));
    let mut unframed = bytes;
    unframed[110] = 5;
    unframed.copy_within(118.., 112);
    assert_eq!(site(Data(&unframed[..232])), Some(loc));
    assert!(site(Data(&unframed[..231])).is_none());
    assert!(site(Data(&bytes[..172])).is_none());
    for (offset, number) in [(131, 181_f64), (139, -91.), (149, f64::NAN), (165, f64::INFINITY)] {
        let mut bad = bytes;
        bad[offset..offset + 8].copy_from_slice(&number.to_le_bytes());
        assert!(site(Data(&bad)).is_none());
    }
    bytes[110] = 0;
    assert!(site(Data(&bytes)).is_none());
}

/// The project stores both light sources together after the solar position.
/// A saved view may have a different sun direction, but shares these sources.
pub(super) fn daylight(v: Data<'_>) -> Option<Daylight> {
    // Variable-length settings precede the image options. Use their framed
    // 57-byte record and the following version tags, never the offset in the
    // project or the colours (which need not be white).
    let mut records = v.0.windows(8).enumerate().filter_map(|(start, tag)| {
        if tag != [1, 1, 57, 0, 0, 0, 1, 0] {
            return None;
        }
        let after = start + 6 + 57;
        let at = match v.0.get(after..)? {
            [0, 8, 1, ..] => after + 75,       // AC27
            [3, 0, 0, 8, 1, ..] => after + 79, // AC30
            _ => return None,
        };
        let sun = Data(v.0.get(at - 35..at + 22)?);
        if sun.bytes(0, 4).ok()? != [1, 0, 1, 0] || sun.bytes(53, 4).ok()? != [2, 0, 1, 0] {
            return None;
        }
        Some(sun)
    });
    let sun = records.next()?;
    if records.next().is_some()
        || sun.number(4).ok()?.abs() > 360.
        || sun.number(12).ok()?.abs() > 90.
        || sun.short(20).ok()? > 1
        || !(1..=12).contains(&sun.short(24).ok()?)
        || !(1..=31).contains(&sun.short(26).ok()?)
        || sun.short(28).ok()? > 23
        || sun.short(30).ok()? > 59
        || sun.short(32).ok()? > 59
        || sun.byte(34).ok()? > 1
    {
        return None;
    }
    let channel = |at| Some(((sun.short(at).ok()? + 128) / 257) as u8);
    let color = |at| Some([channel(at)?, channel(at + 2)?, channel(at + 4)?]);
    let percent = |at| u8::try_from(sun.short(at).ok()?).ok();
    let light = Daylight {
        sun_color: color(35)?,
        sun_intensity: percent(41)?,
        sun_to_ambient: percent(43)?,
        ambient_color: color(45)?,
        ambient_intensity: percent(51)?,
    };
    light.check().ok()?;
    Some(light)
}

#[test]
fn project_daylight_keeps_both_colours_and_rejects_bad_or_ambiguous_frames() {
    let light =
        Daylight { sun_color: [22, 70, 235], ambient_color: [51, 185, 0], sun_intensity: 90, sun_to_ambient: 15, ambient_intensity: 45 };
    for (prefix, gap, version) in [(87, 75, &[0, 8, 1][..]), (162, 79, &[3, 0, 0, 8, 1][..])] {
        let mut v = vec![0; prefix];
        v.extend([1, 1, 57, 0, 0, 0, 1, 0]);
        v.resize(prefix + 63, 0);
        v.extend_from_slice(version);
        v.resize(prefix + 63 + gap - 35, 0);
        v.extend([1, 0, 1, 0]);
        v.extend(125_f64.to_le_bytes());
        v.extend(29_f64.to_le_bytes());
        for n in [1u16, 2022, 5, 14, 11, 45, 59] {
            v.extend(n.to_le_bytes());
        }
        v.push(1);
        let at = v.len();
        for n in [22u16 * 257, 70 * 257, 235 * 257, 90, 15, 51 * 257, 185 * 257, 0, 45, 2, 1] {
            v.extend(n.to_le_bytes());
        }
        assert_eq!(daylight(Data(&v)), Some(light));
        assert_eq!(daylight(Data(&[v.as_slice(), v.as_slice()].concat())), None);
        assert_eq!(daylight(Data(&v[..at + 21])), None);
        for i in [6, 8, 16] {
            let mut bad = v.clone();
            bad[at + i] = 101;
            assert_eq!(daylight(Data(&bad)), None);
        }
    }
}

#[derive(Default)]
struct Tones {
    measured: BTreeMap<Colour, f64>,
    base_fill: bool,
}

impl Tones {
    fn add(&mut self, v: Data<'_>, component: bool, base: Colour, tone: Colour, area: f64) {
        // A projected object can repeat its unlit material on every face.
        // Check the full 16-bit channels. A lit face may happen to have
        // the same high bytes as the material. Many copies of a flat object
        // must not outweigh a measured response at this incidence.
        if component && tone == base && v.0.get(37..43) == Some(&[base[0], base[0], base[1], base[1], base[2], base[2]]) {
            self.base_fill = true;
        } else {
            *self.measured.entry(tone).or_default() += area;
        }
    }

    fn response(&self, base: Colour) -> Option<f64> {
        // Prefer the darker sample for two superimposed rings of equal area.
        self.measured
            .iter()
            .rev()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .and_then(|(&tone, _)| gain(base, tone))
            .or_else(|| if self.base_fill { gain(base, base) } else { None })
    }
}

// Ignore clipped channels and avoid coloured graphic overrides.
fn gain(base: Colour, tone: Colour) -> Option<f64> {
    let mut gains = base
        .into_iter()
        .zip(tone)
        .filter(|(b, c)| *b > 40 && *c < 254)
        .map(|(b, c)| f64::from(c) / (255. * (f64::from(b) / 255.).powf(0.8)));
    let gain = gains.next()?;
    ((0.43..=1.45).contains(&gain) && gains.all(|v| (v - gain).abs() <= 0.05)).then_some(gain)
}

/// A flat face whose edges project along exactly two model axes. Reject
/// oblique contours, holes, ambiguous projections and degenerate rings.
fn face(data: Data<'_>, n: usize, axes: [P2; 3]) -> Option<(usize, f64)> {
    let mut mask = 0u8;
    let mut area = 0.;
    let mut last = None;
    let mut first = None;
    for j in 1..n {
        let [x, y] = data.point::<2>(59 + 16 * j).ok()?;
        let p = P2(x, y);
        first.get_or_insert(p);
        if let Some(P2(a, b)) = last {
            let (dx, dy) = (x - a, y - b);
            if dx.hypot(dy) > 1e-8 {
                let mut hits = axes.iter().enumerate().filter(|(_, v)| (dy * v.0 - dx * v.1).abs() <= 1e-7 * dx.hypot(dy));
                let (k, _) = hits.next()?;
                if hits.next().is_some() {
                    return None;
                }
                mask |= 1 << k;
            }
            area += a * y - x * b;
        }
        last = Some(p);
    }
    if mask.count_ones() != 2 || last?.dist(first?) > 1e-6 || area.abs() < 1e-6 {
        return None;
    }
    Some(((!mask & 7).trailing_zeros() as usize, area.abs()))
}

/// A cylindrical side is a parallelogram with two vertical generators.
/// Recover its horizontal tangent from the projected chord. No projected
/// vertices need to be retained to shade a resized or moved column.
fn column_side(v: Data<'_>, n: usize, [r, u]: [P3; 2]) -> Option<(P3, f64)> {
    if n != 6 || r[2].abs() > 1e-8 || u[2].abs() < 1e-8 {
        return None;
    }
    let det = r[0] * u[1] - r[1] * u[0];
    if det.abs() < 1e-8 {
        return None;
    }
    let at = |i| v.point::<2>(59 + 16 * i).ok().map(|[x, y]| P2(x, y));
    let [a, b, c, d, e] = [at(1usize)?, at(2)?, at(3)?, at(4)?, at(5)?];
    if a.dist(e) > 1e-6 || (b - a).dist(c - d) > 1e-6 {
        return None;
    }
    let (mut h, mut w) = (b - a, c - b);
    if h.0.abs() > w.0.abs() {
        std::mem::swap(&mut h, &mut w);
    }
    if h.0.abs() > 1e-6 || h.1.abs() < 1e-6 || w.0.abs() < 1e-6 {
        return None;
    }
    let x = (w.0 * u[1] - w.1 * r[1]) / det;
    let y = (w.1 * r[0] - w.0 * u[0]) / det;
    Some((unit([-y, x, 0.]), (w.0 * h.1).abs()))
}

fn fills(r: Data<'_>, mut keep: impl FnMut(Data<'_>, usize, Colour)) {
    let Some(header) = r.0.get(79..).and_then(|b| b.windows(4).position(|v| v == [1, 0, 9, 1])).map(|i| i + 79) else { return };
    let Ok(len) = r.int(header + 4) else { return };
    let Ok(image) = r.bytes(header + 8, len) else { return };
    let mut i = 144;
    while i + 59 <= image.len() {
        if image[i..i + 2] != [3, 1] {
            i += 1;
            continue;
        }
        let at = i;
        i += 2;
        let v = Data(&image[at..]);
        let (Ok(size), Ok(n)) = (v.int(2), v.int(55)) else { break };
        // AC27 single-contour, direct RGB fill. Validate the block length
        // and trailing attribute identifier before considering its points.
        if !(5..=openarchistudio_core::model::MAX_POINTS).contains(&n)
            || size != 196 + 16 * n
            || size > v.0.len()
            || v.0[size - 17..size - 1] != image[at - 16..at]
            || v.0[12..14] != [254, 255]
            || v.int(59 + 16 * n) != Ok(1)
        {
            continue;
        }
        keep(v, n, [v.0[38], v.0[40], v.0[42]]);
        i = at + size - 17;
    }
}

pub(super) fn samples(db: &Records, owner: Data<'_>, m: &Model, [r, u]: [P3; 2], sun: P3) -> Vec<LightSample> {
    let back = unit(cross(r, u));
    // Resolve each surface in its own frame. A cabinet and the pieces
    // inside it can have slightly different rotations in the same view.
    let mut weights = BTreeMap::<(Colour, i32, bool), Tones>::new();
    for key in db.many(owner, "document-element") {
        let record = db.get(key);
        let Some(element) = super::views::linked_model(db, record).and_then(|g| m.elements.get(g)) else { continue };
        if let Some(col) = element.column()
            && let Some(t) = m.column_type(element).filter(|t| t.round)
        {
            let name =
                col.params.get(openarchistudio_core::paint::KEY).and_then(|p| p.get("all")).and_then(|s| s.as_str()).unwrap_or(&t.material);
            let Some(mat) = m.materials.get(name) else { continue };
            fills(record, |v, n, target| {
                let Some((normal, area)) = column_side(v, n, [r, u]) else { return };
                let facing = dot(back, normal);
                if facing.abs() < 1e-8 {
                    return;
                }
                let incidence = (facing.signum() * dot(normal, sun) * 100_000.).round() as i32;
                weights.entry((mat.color, incidence, false)).or_default().add(v, false, mat.color, target, area);
            });
            continue;
        }
        let (basis, paint) = match element {
            Element::Floor(f) if f.shape.is_empty() => {
                let Some(paint) = f.params.get(openarchistudio_core::paint::KEY) else { continue };
                let Some(edge) = openarchistudio_core::geom::ring_edges(&f.boundary)
                    .map(|(a, b)| b - a)
                    .max_by(|a, b| a.length().total_cmp(&b.length()))
                else {
                    continue;
                };
                if edge.length() < 1e-5 {
                    continue;
                }
                let P2(x, y) = edge.unit();
                ([[x, y, 0.], [-y, x, 0.], [0., 0., 1.]], Some(paint))
            }
            Element::Component(c) if c.host.is_none() && m.objects.get(&c.object).is_some_and(|o| o.forms.len() == 1) => {
                (m.component_placement(c).axes, None)
            }
            // A flat shell that stands or lies square is a box as well, whichever of its axes is up.
            Element::Shell(s) if s.profile.points.len() == 2 && s.profile.arcs.is_empty() => {
                let axes = s.frame(0.).axes;
                let level = axes.iter().find(|a| a[2].abs() < 1e-8);
                let (Some(&x), true) = (level, axes.iter().any(|a| a[2].abs() > 1. - 1e-8)) else { continue };
                ([x, cross([0., 0., 1.], x), [0., 0., 1.]], None)
            }
            _ => continue,
        };
        if basis[2][2] < 1. - 1e-8 {
            continue;
        }
        let axes = basis.map(|axis| {
            let (x, y) = (dot(r, axis), dot(u, axis));
            let len = x.hypot(y).max(1e-10);
            P2(x / len, y / len)
        });
        let single = std::cell::OnceCell::new();
        fills(record, |v, n, target| {
            let Some((j, area)) = face(v, n, axes) else { return };
            let facing = dot(back, basis[j]);
            if facing.abs() < 1e-8 {
                return;
            }
            let up = j == 2 && facing > 0.;
            let color = if let Some(paint) = paint {
                let side = if j != 2 {
                    "sides"
                } else if up {
                    "top"
                } else {
                    "bottom"
                };
                paint.get(side).and_then(|n| n.as_str()).and_then(|n| m.materials.get(n)).map(|mat| mat.color)
            } else {
                *single.get_or_init(|| {
                    if let Element::Shell(s) = element {
                        let paint = s.params.get(openarchistudio_core::paint::KEY).and_then(|p| p.get("all"));
                        return paint.and_then(|n| n.as_str()).and_then(|n| m.materials.get(n)).map(|mat| mat.color);
                    }
                    let Element::Component(c) = element else { return None };
                    let bodies = m.uncut_pieces(c);
                    let [body] = bodies.as_slice() else { return None };
                    if body.round {
                        return None;
                    }
                    m.materials.get(&body.material).map(|mat| mat.color)
                })
            };
            let Some(color) = color else { return };
            let incidence = (facing.signum() * dot(basis[j], sun) * 100_000.).round() as i32;
            weights.entry((color, incidence, up)).or_default().add(v, matches!(element, Element::Component(_)), color, target, area);
        });
    }
    let mut out = Vec::new();
    for ((base, incidence, up), tones) in weights {
        let Some(gain) = tones.response(base) else { continue };
        out.push(LightSample { base, incidence: f64::from(incidence) / 100_000., up, gain });
    }
    out
}

#[test]
fn lighting_tones_repeated_object_fills_do_not_displace_a_directional_sample() {
    let base = [172, 168, 160];
    let dark = [136, 133, 129];
    let mut v = [0; 43];
    v[37..].copy_from_slice(&[172, 172, 168, 168, 160, 160]);
    let mut tones = Tones::default();
    tones.add(Data(&v), true, base, base, 100.);
    assert_eq!(tones.response(base), gain(base, base));
    v[37..].copy_from_slice(&[15, 136, 19, 133, 28, 129]);
    tones.add(Data(&v), false, base, dark, 2.);
    let response = tones.response(base).unwrap();
    assert_eq!(Some(response), gain(base, dark));
    assert!(response < 0.8);
}

#[test]
fn lighting_tones_preserve_real_samples_with_the_same_high_bytes_and_equal_area_order() {
    let base = [164; 3];
    let mut v = [164; 43];
    let mut tones = Tones::default();
    tones.add(Data(&v), false, base, base, 2.);
    v[39] -= 1;
    tones.add(Data(&v), true, base, base, 2.);
    tones.add(Data(&v), false, base, [139; 3], 3.);
    assert_eq!(tones.response(base), gain(base, base));
    tones.add(Data(&v), false, base, [139; 3], 1.);
    assert_eq!(tones.response(base), gain(base, [139; 3]));
}

#[test]
fn lighting_tones_ignore_tinted_overrides_and_never_resurrect_a_clipped_sample() {
    let mut tones = Tones::default();
    tones.add(Data(&[160; 43]), true, [160; 3], [160; 3], 30.);
    tones.add(Data(&[]), false, [160; 3], [50, 180, 90], 1.);
    assert_eq!(tones.response([160; 3]), gain([160; 3], [160; 3]));
    let mut clipped = Tones::default();
    clipped.add(Data(&[255; 43]), true, [255; 3], [255; 3], 1.);
    assert!(clipped.response([255; 3]).is_none());
}
