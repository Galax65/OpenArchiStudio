//! Visibility and graphics: what a view hides and how it draws the rest, as Revit's
//! Visibility/Graphics does. A view (a level's plan, a section, an elevation or a 3D view) holds
//! [`Graphics`]: overrides by category, by element, and by the project's view filters, each hiding
//! what it matches or drawing it in its own colours, weights and dashes; its lines and fills in
//! projection (what lies below the cut plane, beyond a section's line) apart from those the view
//! cuts. A [`ViewTemplate`] holds the same settings under a name, for views to follow. [`Look`] is
//! what a view's graphics come to for each element: the drawing code asks it what to leave out and
//! how to draw the rest, and it dresses the finished drawing.

use crate::language::Language;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Key;
use crate::model::Model;
use crate::model::ViewRange;
use crate::pen::MAX_PEN;
use crate::pen::Pen;
use crate::render::Rgb;
use crate::schedule;
use openarchistudio_i18n::msg;
use openarchistudio_i18n::ui_msg;
pub use openarchistudio_parametric::graphics::*;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

#[cfg(test)]
mod category_tests;
mod stories;
pub use stories::{StoryBand, StoryMask, StoryRange};

/// The categories a plan, a section or a 3D view draws, and so may hide and override: those of the
/// model, then those of the annotation. An object component is of its object's category (see [`COMPONENTS`]); `component`, which
/// names them all, is no row of its own (see [`COMPONENT`]).
pub const MODEL: [&str; 52] = [
    "wall",
    "floor",
    "ceiling",
    "shaft",
    "mass",
    "toposolid",
    "door",
    "window",
    "room",
    "roomseparator",
    "propertyline",
    "column",
    "structuralcolumn",
    "structuralframing",
    "framingsystem",
    "footing",
    "beam",
    "stripfooting",
    "pipe",
    "duct",
    "conduit",
    "cabletray",
    "wire",
    "downconductor",
    "groundconductor",
    "cable",
    "rebar",
    "furniture",
    "casework",
    "plumbing",
    "drain",
    "pipefitting",
    "pipeaccessory",
    "equipment",
    "outlet",
    "switch",
    "airterminal",
    "earthing",
    "inspectionbox",
    "lighting",
    "generic",
    "dataoutlet",
    "voiceoutlet",
    "patchpanel",
    "rack",
    "stair",
    "ramp",
    "railing",
    "roof",
    "shell",
    "morph",
    "site",
];

/// The categories of object components, the names an object's category goes by in a file: one row each in Visibility/Graphics
/// and Object Styles, in [`MODEL`]. A door's or a window's object is placed in a wall as a door or a window, so it has none.
pub const COMPONENTS: [&str; 18] = [
    "furniture",
    "casework",
    "plumbing",
    "drain",
    "pipefitting",
    "pipeaccessory",
    "equipment",
    "outlet",
    "switch",
    "airterminal",
    "earthing",
    "inspectionbox",
    "lighting",
    "generic",
    "dataoutlet",
    "voiceoutlet",
    "patchpanel",
    "rack",
];

/// The categories of annotation a plan, a section or a 3D view draws. `camera` is a camera view's mark on its level's plan
/// (Revit's Cameras), though the view itself is of category `view3d` ([`category_of`] tells them apart).
pub const ANNOTATION: [&str; 16] = [
    "dimension",
    "tag",
    "text",
    "line",
    "region",
    "spot",
    "spotcoordinate",
    "grid",
    "level",
    "section",
    "elevation",
    "camera",
    "circuit",
    "annotation",
    "northarrow",
    "scopebox",
];

/// The point clouds, which views hide and override as Revit's Visibility/Graphics does on a tab of their own: not a model
/// category, so Object Styles has no row for them.
pub const SCANS: [&str; 1] = ["pointcloud"];

/// The CAD imports, which views hide and override on a tab of their own too, as Revit's Imported Categories.
pub const IMPORTED: [&str; 1] = ["cadimport"];

/// The parts of a curtain wall, which Object Styles has a row each for, as Revit's Curtain Panels and Curtain Wall Mullions.
pub const CURTAIN_PARTS: [&str; 2] = ["curtainpanel", "mullion"];

/// Walls' subcategories of their layers' functions, each function's.
pub const WALL_LAYERS: [(crate::model::Function, &str); 5] = [
    (crate::model::Function::Structure, "wallstructure"),
    (crate::model::Function::Substrate, "wallsubstrate"),
    (crate::model::Function::Thermal, "wallthermal"),
    (crate::model::Function::Membrane, "wallmembrane"),
    (crate::model::Function::Finish, "wallfinish"),
];

/// A stair's subcategories, in the order a part of a stair's solid or its plan names one by (`StairPart as usize`).
pub const STAIR_SUBS: [&str; 9] =
    ["stairrun", "stairriser", "stairlanding", "stairsupport", "stairfinish", "stairpath", "staircutmark", "stairnumber", "stairheadroom"];

/// A railing's subcategories, in the order of its parts' kinds (`RailingPartKind as usize`).
pub const RAILING_SUBS: [&str; 4] = ["railingrail", "railingpost", "railingbaluster", "railingpanel"];

/// The tag a solid of a railing's part of `kind` carries: after a stair's parts' ([`StairPart::tag`]).
pub fn railing_tag(kind: crate::model::RailingPartKind) -> u8 {
    STAIR_SUBS.len() as u8 + 1 + kind as u8
}

/// What a part of a stair is, for its subcategory: the index into [`STAIR_SUBS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StairPart {
    Runs,
    Risers,
    Landings,
    Supports,
    Finishes,
    Path,
    CutMark,
    Numbers,
    Headroom,
}

impl StairPart {
    /// Its subcategory's key.
    pub fn key(self) -> &'static str {
        STAIR_SUBS.get(self as usize).copied().unwrap_or("stair")
    }

    /// The part a solid tagged `tag` is (1 + its index; 0, none).
    pub fn of_tag(tag: u8) -> Option<StairPart> {
        use StairPart::*;
        [Runs, Risers, Landings, Supports, Finishes, Path, CutMark, Numbers, Headroom].get(usize::from(tag).checked_sub(1)?).copied()
    }

    /// The tag a solid of this part carries.
    pub fn tag(self) -> u8 {
        self as u8 + 1
    }
}

/// The subcategory `key` is, if it is one.
pub fn sub(key: &str) -> Option<&'static Sub> {
    SUBCATEGORIES.iter().find(|s| s.key == key)
}

/// The categories a 3D view hides unless it shows them: rooms, which a 3D view draws, once shown, as see-through solids in
/// the selection's colour (and a selected one whatever it says). Every new 3D view starts with them hidden.
pub const OFF_IN_3D: [&str; 1] = ["room"];

/// Whether `key` is hidden unless a view shows it.
pub fn off_unless_shown(key: &str) -> bool {
    sub(key).is_some_and(|s| s.off)
}

/// The category views and Object Styles know element `e` by: its own, but for a component, which is of its object's category
/// (`component` when its object is gone, or is a door's or a window's).
pub fn category_of(m: &Model, e: &Element) -> &'static str {
    match e {
        Element::Component(c) => m.objects.get(&c.object).and_then(|f| component_category(f.category)).unwrap_or(COMPONENT),
        // A 3D view's dimensions are Dimensions to its Visibility/Graphics.
        Element::Dimension3D(_) => "dimension",
        // A camera view is drawn as its mark on a plan, one of the Cameras; a 3D view with no camera is drawn nowhere.
        Element::View3D(v) if v.camera.is_some() => "camera",
        other => other.category(),
    }
}

/// Whether views draw element `e`, and so may hide it and override it: whether they draw its category ([`category_of`]).
pub fn draws(m: &Model, e: &Element) -> bool {
    drawn(category_of(m, e))
}

/// Whether `category` is one of the model's: a row of [`MODEL`], or `component`, which names the object categories.
pub fn is_model(category: &str) -> bool {
    MODEL.contains(&category) || category == COMPONENT
}

/// Whether views draw elements of `category`, or hide and show it (a subcategory).
pub fn drawn(category: &str) -> bool {
    is_model(category)
        || ANNOTATION.contains(&category)
        || SCANS.contains(&category)
        || IMPORTED.contains(&category)
        || sub(category).is_some()
}

/// How much of a mass a 3D view sees through, percent, unless its graphics say otherwise.
pub const MASS_TRANSPARENCY: u8 = 60;

/// The most overrides a view holds (by category, and by element), the filters it applies, and the view
/// filters and view templates a project has.
pub const MAX_ENTRIES: usize = 100_000;

pub const MAX_APPLIED: usize = 32;

pub const MAX_FILTERS: usize = 64;

pub const MAX_TEMPLATES: usize = 64;

/// The most edges of Linework a view holds: each is split out of its element's lines when the view is drawn.
pub const MAX_LINEWORK: usize = 2000;

/// How a 3D view draws its surfaces. Shaded: lit, in their materials' colours and textures. Hidden line: paper-white, with
/// their edges, what a face hides staying hidden. Wireframe: edges only, every one, seen through the faces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualStyle {
    #[default]
    Shaded,
    HiddenLine,
    Wireframe,
}

impl VisualStyle {
    pub const ALL: [VisualStyle; 3] = [VisualStyle::Shaded, VisualStyle::HiddenLine, VisualStyle::Wireframe];

    /// What it is called, in English.
    pub fn name(self) -> &'static str {
        match self {
            VisualStyle::Shaded => ui_msg!("Shaded"),
            VisualStyle::HiddenLine => ui_msg!("Hidden Line"),
            VisualStyle::Wireframe => ui_msg!("Wireframe"),
        }
    }

    /// A style by its name, in any case, its words apart by a space, an underscore or nothing: `Hidden Line`, `hidden_line`.
    pub fn parse(s: &str) -> Option<VisualStyle> {
        let plain = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        VisualStyle::ALL.into_iter().find(|v| plain(v.name()) == plain(s))
    }
}

/// How a line is dashed: not at all, or in dashes or dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dash {
    Solid,
    Dashed,
    Dotted,
}

impl Dash {
    /// The on and off lengths a line is drawn with, px, on paper `k` times [`crate::sheet::DENSITY`] pixels to the mm.
    pub fn pattern(self, k: f32) -> Option<Vec<f32>> {
        match self {
            Dash::Solid => None,
            Dash::Dashed => crate::render::on_paper(&crate::render::DASHED, k),
            Dash::Dotted => crate::render::on_paper(&[2.0, 4.0], k),
        }
    }
}

/// A colour as JSON gives it: `[r, g, b]`, each 0 to 255, or `"#rrggbb"`.
pub mod rgb {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serializer;
    use serde_json::Value;

    pub fn serialize<S: Serializer>(c: &Option<[u8; 3]>, s: S) -> Result<S::Ok, S::Error> {
        match c {
            Some(c) => s.collect_seq(c),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[u8; 3]>, D::Error> {
        let v = Value::deserialize(d)?;
        if v.is_null() {
            return Ok(None);
        }
        crate::commands::colour(&v)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom(format!("{v} isn't a colour: [r, g, b], each 0 to 255, or \"#rrggbb\"")))
    }
}

/// One overridden pattern layer. No pattern explicitly hides the layer; no layer override inherits it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PatternFill {
    pub pattern: Option<String>,
    pub color: [u8; 3],
}

/// How lines and fills draw: line settings, the solid fill colour, and independent pattern layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    #[serde(with = "rgb", skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<Pen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dash: Option<Dash>,
    #[serde(with = "rgb", skip_serializing_if = "Option::is_none")]
    pub fill: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<PatternFill>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<PatternFill>,
    /// In plans, suppress this style's interior paint; false explicitly restores it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_fill: Option<bool>,
}

impl Style {
    pub fn is_empty(&self) -> bool {
        *self == Style::default()
    }

    /// This style's settings, and `base`'s where it has none.
    fn over(&self, base: &Style) -> Style {
        Style {
            color: self.color.or(base.color),
            weight: self.weight.or(base.weight),
            dash: self.dash.or(base.dash),
            fill: self.fill.or(base.fill),
            foreground: self.foreground.clone().or_else(|| base.foreground.clone()),
            background: self.background.clone().or_else(|| base.background.clone()),
            no_fill: self.no_fill.or(base.no_fill),
        }
    }

    fn check(&self, who: &str) -> Result<(), String> {
        if let Some(w) = self.weight
            && !w.is_valid()
        {
            return Err(format!("{who}: a line weight is a pen, 0 (a hairline) to {MAX_PEN}, not {}", w.0));
        }
        Ok(())
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(x: &u8) -> bool {
    *x == 0
}

fn is_fine(d: &Detail) -> bool {
    *d == Detail::Fine
}

fn is_shaded(v: &VisualStyle) -> bool {
    *v == VisualStyle::Shaded
}

/// How a view draws something: hidden, or its lines and fills as they are in projection and
/// where the view cuts them, lightened (`halftone`, halfway to the paper), and in 3D seen through
/// (`transparency`, percent).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Override {
    #[serde(skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(skip_serializing_if = "Style::is_empty")]
    pub projection: Style,
    #[serde(skip_serializing_if = "Style::is_empty")]
    pub cut: Style,
    #[serde(skip_serializing_if = "is_false")]
    pub halftone: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub transparency: u8,
    /// Shown, a subcategory hidden unless a view shows it ([`Sub::off`]).
    #[serde(skip_serializing_if = "is_false")]
    pub shown: bool,
    /// How a point cloud's points are coloured: by their own colours, their height or their intensity (Revit's Color Mode).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan: Option<ScanColour>,
    /// Elevations at the first and last end of a grid in this section or elevation.
    /// Their order also chooses the orientation of its start and end symbols.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_extent: Option<[f64; 2]>,
}

/// What a view colours a point cloud's points by: their own colours (`normal`), their height (`elevation`, through
/// [`RAMP`] from `low` to `high`, mm in the model, or the scan's own foot and head where they aren't given), or their
/// intensity (`intensity`, grey from the least to the most in the file; a scan with none keeps its own colours).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanColour {
    pub by: ScanBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
}

/// What [`ScanColour`] colours by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanBy {
    #[default]
    Normal,
    Elevation,
    /// By intensity, through the colours of [`RAMP`] from the weakest return to the strongest, as a surveyor's viewer shows it.
    Intensity,
}

/// The colours a height runs through, from the foot to the head: blue, cyan, green, yellow, red.
pub const RAMP: [Rgb; 5] = [Rgb(0, 0, 255), Rgb(0, 255, 255), Rgb(0, 255, 0), Rgb(255, 255, 0), Rgb(255, 0, 0)];

/// The colour `t` of the way along [`RAMP`], clamped to its ends.
pub fn ramp(t: f64) -> Rgb {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 } * (RAMP.len() - 1) as f64;
    let i = (t.floor() as usize).min(RAMP.len() - 2);
    let f = t - i as f64;
    let (a, b) = (RAMP[i], RAMP[i + 1]);
    let mix = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * f).round().clamp(0.0, 255.0) as u8;
    Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// The colour of intensity `v` (0 to 255 over its file's range) of a scan whose intensities rank as `levels` says
/// ([`crate::cloud::Cloud::intensity_levels`]): along [`RAMP`] by its rank, so what's weak is blue and what's strong is red.
pub fn intensity_colour(v: u8, levels: &[u8; 256]) -> Rgb {
    ramp(f64::from(levels[usize::from(v)]) / 255.0)
}

impl ScanColour {
    fn check(&self, who: &str) -> Result<(), String> {
        for (k, v) in [("low", self.low), ("high", self.high)] {
            if v.is_some_and(|v| !(v.is_finite() && v.abs() <= crate::model::MAX_COORD)) {
                return Err(format!("{who}: the scan's colours' {k} is a height in mm, not {v:?}"));
            }
        }
        if let (Some(lo), Some(hi)) = (self.low, self.high)
            && lo >= hi
        {
            return Err(format!("{who}: the scan's colours run from a low ({lo}) below their high ({hi})"));
        }
        Ok(())
    }
}

impl Override {
    pub(crate) fn check_patterns(&self, m: &Model) -> Result<(), String> {
        for s in [&self.projection, &self.cut] {
            for name in [&s.foreground, &s.background].into_iter().flatten().filter_map(|p| p.pattern.as_ref()) {
                if !m.fill_patterns.contains_key(name) {
                    return Err(format!("there's no fill pattern `{name}`"));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn patterns_mut(&mut self) -> impl Iterator<Item = &mut String> {
        [&mut self.projection, &mut self.cut]
            .into_iter()
            .flat_map(|s| [&mut s.foreground, &mut s.background])
            .flatten()
            .filter_map(|p| p.pattern.as_mut())
    }

    pub fn is_empty(&self) -> bool {
        *self == Override::default()
    }

    /// This override's settings, and `base`'s where it has none.
    fn over(&self, base: &Override) -> Override {
        Override {
            hidden: self.hidden || base.hidden,
            projection: self.projection.over(&base.projection),
            cut: self.cut.over(&base.cut),
            halftone: self.halftone || base.halftone,
            transparency: if self.transparency > 0 { self.transparency } else { base.transparency },
            shown: self.shown || base.shown,
            scan: self.scan.or(base.scan),
            grid_extent: self.grid_extent.or(base.grid_extent),
        }
    }

    pub(crate) fn check(&self, who: &str) -> Result<(), String> {
        self.projection.check(&format!("{who} projection"))?;
        self.cut.check(&format!("{who} cut"))?;
        if self.transparency > 100 {
            return Err(format!("{who}: transparency is a percent, 0 to 100, not {}", self.transparency));
        }
        if let Some([a, b]) = self.grid_extent
            && (!a.is_finite() || !b.is_finite() || a.abs().max(b.abs()) > 1e8 || (a - b).abs() < 0.001)
        {
            return Err(format!("{who}: invalid grid elevations"));
        }
        if let Some(c) = &self.scan {
            c.check(who)?;
        }
        Ok(())
    }
}

/// A view filter a view applies: its override for what the filter picks out (hidden, or drawn
/// another way). Filters apply in order, the first prevailing where they disagree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "AppliedJson", into = "AppliedJson")]
pub struct Applied {
    pub filter: String,
    pub over: Override,
}

/// An applied filter as JSON has it: the override's settings beside the filter's name.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppliedJson {
    filter: String,
    #[serde(default, skip_serializing_if = "is_false")]
    hidden: bool,
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    projection: Style,
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    cut: Style,
    #[serde(default, skip_serializing_if = "is_false")]
    halftone: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    transparency: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scan: Option<ScanColour>,
}

impl From<AppliedJson> for Applied {
    fn from(a: AppliedJson) -> Applied {
        let over = Override {
            hidden: a.hidden,
            projection: a.projection,
            cut: a.cut,
            halftone: a.halftone,
            transparency: a.transparency,
            shown: false,
            scan: a.scan,
            grid_extent: None,
        };
        Applied { filter: a.filter, over }
    }
}

impl From<Applied> for AppliedJson {
    fn from(a: Applied) -> AppliedJson {
        let Override { hidden, projection, cut, halftone, transparency, scan, .. } = a.over;
        AppliedJson { filter: a.filter, hidden, projection, cut, halftone, transparency, scan }
    }
}

/// Light sources shared by the project's views. The sun's position and
/// cast shadows belong to each view and can change independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Daylight {
    pub sun_color: [u8; 3],
    pub ambient_color: [u8; 3],
    pub sun_intensity: u8,
    pub ambient_intensity: u8,
    pub sun_to_ambient: u8,
}

impl Default for Daylight {
    fn default() -> Self {
        // Start manual edits with the native viewer's neutral lighting.
        Self { sun_color: [255; 3], ambient_color: [255; 3], sun_intensity: 38, ambient_intensity: 62, sun_to_ambient: 0 }
    }
}

impl Daylight {
    pub fn check(self) -> Result<(), String> {
        if self.sun_intensity > 100 || self.ambient_intensity > 100 || self.sun_to_ambient > 100 {
            return Err("daylight intensities and contribution must be percentages from 0 to 100".into());
        }
        Ok(())
    }

    /// Incident ambient and direct RGB, before reflection by the finish.
    /// The ambient light also receives a share of the coloured sunlight.
    pub fn factors(self) -> ([f64; 3], [f64; 3]) {
        let energy = |c: u8, intensity: u8| f64::from(c) * f64::from(intensity) / 25500.;
        let direct = self.sun_color.map(|c| energy(c, self.sun_intensity));
        let ambient = std::array::from_fn(|i| {
            energy(self.ambient_color[i], self.ambient_intensity) + direct[i] * f64::from(self.sun_to_ambient) / 100.
        });
        (ambient, direct)
    }
}

/// Parallel sunlight. Azimuth in the XY plane counterclockwise from +X,
/// altitude above the horizon and the percentage of light removed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sun {
    pub shadows: bool,
    pub contours: bool,
    pub azimuth: f64,
    pub altitude: f64,
    pub strength: u8,
}

impl Default for Sun {
    fn default() -> Self {
        Self { shadows: false, contours: false, azimuth: 315., altitude: 45., strength: 30 }
    }
}

impl Sun {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// Unit vector from the model towards the sun in world coordinates.
    pub fn direction(self) -> [f64; 3] {
        let (y, x) = self.azimuth.to_radians().sin_cos();
        let (z, horizontal) = self.altitude.to_radians().sin_cos();
        [x * horizontal, y * horizontal, z]
    }
    pub fn check(self) -> Result<(), String> {
        if !(0.0..=360.0).contains(&self.azimuth) || !(0.1..=90.0).contains(&self.altitude) || self.strength > 100 {
            return Err("sun azimuth, altitude or shadow strength out of range".into());
        }
        Ok(())
    }
    pub fn enabled(self) -> bool {
        self.shadows && self.strength != 0
    }
}

/// Pens are indices in the palette chosen by the view or its placement.
/// The model's own outline remains in force when there is no override.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Projection {
    /// Modulate visible surface colours by the lighting of the projection.
    pub shaded_fill: bool,
    pub cut_fill: bool,
    pub cut_pen: Option<u8>,
    pub outline_pen: Option<u8>,
    pub transparency: bool,
    pub hidden_edges: bool,
    pub hidden_pen: u8,
    pub hidden_style: Option<String>,
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            shaded_fill: true,
            cut_fill: true,
            cut_pen: None,
            outline_pen: None,
            transparency: true,
            hidden_edges: false,
            hidden_pen: 1,
            hidden_style: None,
        }
    }
}

impl Projection {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A view's visibility and graphics: overrides by category (`categories`, the category's name),
/// by the project's view filters, and by element (`elements`, its GUID); the template it follows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Graphics {
    #[serde(skip_serializing_if = "Projection::is_default")]
    pub projection: Projection,
    /// The stories a 3D view or document shows. None for the full height of the model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stories_3d: Option<StoryRange>,
    #[serde(skip_serializing_if = "Sun::is_default")]
    pub sun: Sun,
    /// Lengths in dimension strings. None follows the project's units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dimension_format: Option<crate::dims::DimensionFormat>,
    #[serde(skip_serializing_if = "is_zero_layer")]
    pub layer_combination: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_options_id: Option<Guid>,
    /// None inherits the source code, an empty string suppresses it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_code: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub view_name_from_source: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<String, Override>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Applied>,
    /// By element, its GUID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub elements: BTreeMap<Guid, Override>,
    /// The phase it shows (the project's last unless it says), and the phase filter that says how
    /// each status of what's in it shows (every status as its category does, unless it says).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase_filter: Option<String>,
    /// The design option it shows of each set, by set (a set's primary, unless it says).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, String>,
    /// The scale, 1 : `scale`, a plan's or a section's annotation is sized for; none, annotation keeps its size on screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// How much it draws of what it cuts.
    #[serde(skip_serializing_if = "is_fine")]
    pub detail: Detail,
    /// Structure shown by this view, independently of manual category overrides.
    #[serde(skip_serializing_if = "StructureDisplay::entire")]
    pub structure: StructureDisplay,
    /// How a 3D view draws its surfaces.
    #[serde(skip_serializing_if = "is_shaded")]
    pub style: VisualStyle,
    /// Canvas grid owned by this view, or supplied by its view template.
    #[serde(skip_serializing_if = "crate::background_grid::BackgroundGrid::is_default")]
    pub background_grid: crate::background_grid::BackgroundGrid,
    /// Revit's Linework: an edge of an element drawn in a line style of the view's own, or not at all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub linework: Vec<Linework>,
    /// The layers of each CAD drawing it hides, by the drawing's name: Revit's Imported Categories, layer by layer.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, BTreeSet<String>>,
    /// How stairs show in this view's plan, in place of what their types say; none, as each type says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stairs: Option<crate::model::PlanShows>,
    /// Which north is up in a plan: project north, or true north (turned by the active location's angle to it).
    #[serde(skip_serializing_if = "Orientation::is_project")]
    pub orientation: Orientation,
    /// Initial 2D window, independent of the model crop. Its midpoint is in the view's unturned
    /// coordinates. Width and height are measured along the displayed axes, in mm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<[crate::geom::P2; 2]>,
    /// Additional counterclockwise rotation of the view in degrees.
    #[serde(skip_serializing_if = "unturned")]
    pub rotation: f64,
    /// Fit visible contents when the view is opened or placed. Keep the saved window for later.
    #[serde(skip_serializing_if = "is_false")]
    pub zoom_fit: bool,
    /// Keep the last window on opening only. Placing or publishing still uses the saved settings.
    #[serde(skip_serializing_if = "is_false")]
    pub zoom_ignore: bool,
}

/// A view filter on material functions and construction elements. It never
/// changes the skins or recomputes joints after a finish is taken away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureDisplay {
    #[default]
    EntireModel,
    WithoutFinishes,
    CoreOnly,
    LoadBearingCoreOnly,
}

impl StructureDisplay {
    fn entire(&self) -> bool {
        *self == Self::EntireModel
    }

    fn hides(self, f: crate::model::Function) -> bool {
        match self {
            Self::EntireModel => false,
            Self::WithoutFinishes => f == crate::model::Function::Finish,
            Self::CoreOnly | Self::LoadBearingCoreOnly => f != crate::model::Function::Structure,
        }
    }

    fn excludes(self, m: &Model, e: &Element, category: &str) -> bool {
        if self != Self::LoadBearingCoreOnly
            || !is_model(category)
            || matches!(e, Element::Room(_) | Element::RoomSeparator(_) | Element::PropertyLine(_) | Element::Toposolid(_))
        {
            return false;
        }
        // Undefined is not load-bearing. An explicitly assigned project
        // parameter takes precedence over a native structural category.
        if let Some(value) = e.params().and_then(|p| p.get(STRUCTURAL_FUNCTION)) {
            return value.as_str() != Some(LOAD_BEARING);
        }
        if m.parameters.get(STRUCTURAL_FUNCTION).is_some_and(|p| p.applies_to(m, e)) {
            return true;
        }
        !matches!(
            e,
            Element::StructuralColumn(_)
                | Element::Beam(_)
                | Element::Footing(_)
                | Element::StripFooting(_)
                | Element::FramingSystem(_)
                | Element::FramingMember(_)
                | Element::Rebar(_)
        ) && !matches!(e, Element::Floor(f) if f.structural)
    }
}

/// The editable instance parameter used for structural classification.
pub const STRUCTURAL_FUNCTION: &str = "Structural Function";
pub const LOAD_BEARING: &str = "Load-bearing";

fn unturned(angle: &f64) -> bool {
    *angle == 0.
}

/// Which north a plan has up, as Revit's view Orientation: Project North (the model's y), or True North (the active
/// location's), the plan turned on screen by the angle between them; the model never moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    ProjectNorth,
    TrueNorth,
}

impl Orientation {
    pub fn is_project(&self) -> bool {
        *self == Orientation::ProjectNorth
    }
}

/// An edge of `element` as the view draws it, from `from` to `to` (mm in the view's terms), in line style `style` instead
/// of its own; none, it isn't drawn (Revit's `<Invisible lines>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linework {
    pub element: Guid,
    pub from: crate::geom::P2,
    pub to: crate::geom::P2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

fn is_zero_layer(id: &u32) -> bool {
    *id == 0
}

impl Graphics {
    /// Start a camera with the working view's layer selection and datum
    /// visibility. Either view can select another combination independently.
    pub fn for_camera(source: Option<&Graphics>) -> Graphics {
        let mut g = Graphics {
            layer_combination: source.map_or(0, |s| s.layer_combination),
            structure: source.map_or(StructureDisplay::default(), |s| s.structure),
            model_options_id: source.and_then(|s| s.model_options_id),
            dimension_format: source.and_then(|s| s.dimension_format),
            stories_3d: source.and_then(|s| s.stories_3d),
            ..Graphics::default()
        };
        if source.is_none_or(|s| !s.shows_in_3d("level")) {
            g.categories.entry("level".into()).or_default().hidden = true;
        }
        g
    }

    pub fn is_default(&self) -> bool {
        *self == Graphics::default()
    }

    /// The scale, 1 : n, these hold a view at in a project in `units`: their own, else the units' default (1 : 100, or
    /// 1/8" = 1'-0"). Every plan, section and elevation has a scale, so what it draws is paper at that scale: its
    /// lettering, marks and pens. Read it of [`Graphics::resolved`] for the one in force, as [`scale_of`] does.
    pub fn scale_n(&self, units: crate::units::Units) -> f64 {
        self.scale.unwrap_or_else(|| units.default_scale())
    }

    /// The settings in force: these, but for the groups the template followed controls, which are its.
    pub fn resolved(&self, m: &Model) -> std::borrow::Cow<'_, Graphics> {
        let Some(t) = self.template.as_ref().and_then(|n| m.view_templates.get(n)) else { return std::borrow::Cow::Borrowed(self) };
        let mut g = self.clone();
        if t.controls.contains(&Group::Categories) {
            g.categories = t.graphics.categories.clone();
        }
        if t.controls.contains(&Group::Stairs) {
            g.stairs = t.graphics.stairs;
        }
        if t.controls.contains(&Group::Filters) {
            g.filters = t.graphics.filters.clone();
        }
        if t.controls.contains(&Group::Phase) {
            (g.phase, g.phase_filter) = (t.graphics.phase.clone(), t.graphics.phase_filter.clone());
        }
        if t.controls.contains(&Group::Options) {
            g.options = t.graphics.options.clone();
        }
        if t.controls.contains(&Group::Scale) {
            g.scale = t.graphics.scale;
        }
        if t.controls.contains(&Group::Detail) {
            g.detail = t.graphics.detail;
        }
        if t.controls.contains(&Group::Style) {
            g.style = t.graphics.style;
        }
        if t.controls.contains(&Group::BackgroundGrid) {
            g.background_grid = t.graphics.background_grid;
        }
        std::borrow::Cow::Owned(g)
    }

    /// The view template it follows, when that controls `group`: the group's settings aren't the view's own to change.
    pub fn controlled_by(&self, m: &Model, group: Group) -> Option<&str> {
        let name = self.template.as_deref()?;
        m.view_templates.get(name)?.controls.contains(&group).then_some(name)
    }

    /// Whether it hides and overrides nothing: its scale and detail level change what the drawing code draws, not what a
    /// view's [`Look`] says to leave out.
    fn draws_as_is(&self) -> bool {
        (&self.template, &self.phase, &self.phase_filter) == (&None, &None, &None)
            && self.categories.is_empty()
            && self.filters.is_empty()
            && self.elements.is_empty()
            && self.options.is_empty()
            && self.structure != StructureDisplay::LoadBearingCoreOnly
    }

    /// Whether a 3D view with these graphics draws category `c`: as [`Graphics::hides`] says, and one of [`OFF_IN_3D`] only
    /// where the view shows it.
    pub fn shows_in_3d(&self, c: &str) -> bool {
        !self.hides(c) && (!OFF_IN_3D.contains(&c) || self.categories.get(c).is_some_and(|o| o.shown))
    }

    /// Whether category or subcategory `c` is hidden: hidden itself, off and not shown, or its category hidden.
    pub fn hides(&self, c: &str) -> bool {
        let own = match self.categories.get(c) {
            Some(o) => o.hidden || (off_unless_shown(c) && !o.shown),
            None => off_unless_shown(c),
        };
        own || sub(c).is_some_and(|s| self.hides(s.parent)) || (COMPONENTS.contains(&c) && self.hides(COMPONENT))
    }

    /// These with `component` split into the object categories it names: each takes its own override laid over it, and
    /// `component` is gone. What a view draws is the same, and every category has the row an editor shows it by.
    pub fn split_component(&mut self) {
        let Some(all) = self.categories.remove(COMPONENT) else { return };
        for key in COMPONENTS {
            let merged = self.categories.get(key).map_or_else(|| all.clone(), |own| own.over(&all));
            self.categories.insert(key.to_string(), merged);
        }
    }

    /// The category that hides `c` from this view, the one to show to bring it back: `c` itself, else what it is under
    /// (`component`, for a category of an object component). None when it isn't hidden.
    pub fn hidden_by(&self, c: &'static str) -> Option<&'static str> {
        let own = match self.categories.get(c) {
            Some(o) => o.hidden || (off_unless_shown(c) && !o.shown),
            None => off_unless_shown(c),
        };
        if own {
            return Some(c);
        }
        let parent = sub(c).map(|s| s.parent).or_else(|| COMPONENTS.contains(&c).then_some(COMPONENT))?;
        self.hidden_by(parent)
    }

    /// Whether it is sound in `m`: known categories, overrides in range, filters and the template
    /// there are.
    pub fn check(&self, m: &Model) -> Result<(), String> {
        m.model_options.check_id(self.model_options_id)?;
        if let Some(stories) = self.stories_3d {
            stories.check(m)?;
        }
        if let Some(format) = self.dimension_format {
            format.check()?;
        }
        if self.view_code.as_ref().is_some_and(|s| s.chars().count() > crate::model::MAX_TEXT || s.chars().any(char::is_control)) {
            return Err("invalid view ID".into());
        }
        if let Some([a, b]) = self.zoom
            && (!(b.0 - a.0 >= 1e-6 && b.1 - a.1 >= 1e-6) || [a.0, a.1, b.0, b.1].iter().any(|v| v.abs() > crate::model::MAX_COORD))
        {
            return Err("zoom must be an ordered pair of window corners within the coordinate limits".into());
        }
        if !self.rotation.is_finite() || self.rotation.abs() > 360. {
            return Err("view rotation must be between -360 and 360 degrees".into());
        }
        self.background_grid.check()?;
        self.sun.check()?;
        let projection = &self.projection;
        if projection.hidden_pen == 0 || projection.outline_pen == Some(0) || projection.cut_pen == Some(0) {
            return Err("a projection pen must be in 1..255".into());
        }
        if let Some(key) = &projection.hidden_style
            && !m.line_styles.contains_key(key)
        {
            return Err(format!("unknown hidden edge line style {key}"));
        }
        if self.categories.len() > MAX_ENTRIES || self.elements.len() > MAX_ENTRIES {
            return Err(format!("it has more than {MAX_ENTRIES} overrides"));
        }
        if self.filters.len() > MAX_APPLIED {
            return Err(format!("it applies {} filters; a view applies up to {MAX_APPLIED}", self.filters.len()));
        }
        for (c, o) in &self.categories {
            if !drawn(c) {
                return Err(format!(
                    "`{c}` isn't a category views draw; there are: {}",
                    MODEL
                        .iter()
                        .chain(&ANNOTATION)
                        .chain(&SCANS)
                        .chain(&IMPORTED)
                        .chain(&[COMPONENT])
                        .copied()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if o.grid_extent.is_some() {
                return Err("give grid elevations for an individual grid".into());
            }
            o.check(&format!("category `{c}`"))?;
        }
        for (id, o) in &self.elements {
            if o.grid_extent.is_some() && !matches!(m.elements.get(*id), Some(Element::Grid(_))) {
                return Err(format!("element {id} is not a grid"));
            }
            o.check(&format!("element {id}"))?;
        }
        if self.linework.len() > MAX_LINEWORK {
            return Err(format!(
                "it has {} edges of Linework; a view holds up to {MAX_LINEWORK}, so take some off (linework with remove)",
                self.linework.len()
            ));
        }
        for (i, l) in self.linework.iter().enumerate() {
            let ends = [l.from, l.to];
            if !ends.iter().all(|p| p.is_finite() && p.0.abs() <= crate::model::MAX_COORD && p.1.abs() <= crate::model::MAX_COORD) {
                return Err(format!("Linework edge {i}: its ends are numbers within {} mm", crate::model::MAX_COORD));
            }
            if let Some(st) = &l.style
                && !m.line_styles.contains_key(st)
            {
                return Err(format!("Linework edge {i}: there's no line style `{st}`{}", known(m.line_styles.keys())));
            }
        }
        for o in self.categories.values().chain(self.elements.values()).chain(self.filters.iter().map(|a| &a.over)) {
            o.check_patterns(m)?;
        }
        if self.layers.len() > crate::cad::MAX_CADS || self.layers.values().any(|l| l.len() > crate::model::MAX_HIDDEN) {
            return Err(format!(
                "it hides layers of more than {} CAD drawings, or more than {} of one",
                crate::cad::MAX_CADS,
                crate::model::MAX_HIDDEN
            ));
        }
        for (cad, layers) in &self.layers {
            if let Some(n) = std::iter::once(cad).chain(layers).find(|n| n.chars().count() > crate::model::MAX_TEXT) {
                return Err(format!("the layer or drawing `{n}` is longer than {} characters", crate::model::MAX_TEXT));
            }
        }
        let mut seen = BTreeSet::new();
        for a in &self.filters {
            if !m.view_filters.contains_key(&a.filter) {
                return Err(format!("there's no view filter `{}`{}", a.filter, known(m.view_filters.keys())));
            }
            if !seen.insert(a.filter.as_str()) {
                return Err(format!("filter `{}` is applied twice", a.filter));
            }
            a.over.check(&format!("filter `{}`", a.filter))?;
        }
        if let Some(t) = &self.template
            && !m.view_templates.contains_key(t)
        {
            return Err(format!("there's no view template `{t}`{}", known(m.view_templates.keys())));
        }
        if let Some(p) = &self.phase
            && !m.phases.contains(p)
        {
            return Err(format!("there's no phase `{p}` (there are: {})", m.phases.join(", ")));
        }
        if let Some(f) = &self.phase_filter
            && !m.phase_filters.contains_key(f)
        {
            return Err(format!("there's no phase filter `{f}`{}", known(m.phase_filters.keys())));
        }
        if let Some(n) = self.scale
            && !SCALES.contains(&n)
        {
            return Err(format!("its scale 1 : {n} isn't between 1 : {} and 1 : {}", SCALES.start(), SCALES.end()));
        }
        if self.options.len() > crate::phasing::MAX_OPTION_SETS {
            return Err(format!(
                "it chooses options of {} sets; a project has up to {}",
                self.options.len(),
                crate::phasing::MAX_OPTION_SETS
            ));
        }
        for (set, option) in &self.options {
            match m.option_sets.get(set) {
                None => return Err(format!("there's no design option set `{set}`{}", known(m.option_sets.keys()))),
                Some(s) if !s.options.contains(option) => {
                    return Err(format!("design option set `{set}` has no option `{option}` (there are: {})", s.options.join(", ")));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

/// ` (there are: a, b)`, or nothing when there are none.
fn known<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let names: Vec<&str> = names.map(String::as_str).collect();
    if names.is_empty() { String::new() } else { format!(" (there are: {})", names.join(", ")) }
}

/// A view filter: the elements of its categories that hold every one of its rules (a schedule
/// filter's: a field, how to compare it, a value), for views to hide or override.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewFilter {
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<schedule::Filter>,
}

impl ViewFilter {
    /// The elements it picks out.
    pub fn matching(&self, m: &Model) -> BTreeSet<Id> {
        schedule::picks(m, &self.categories, &self.rules)
    }
}

impl ViewFilter {
    /// Whether it is sound: categories there are schedules of, and rules every one of them has.
    pub fn check(&self, m: &Model) -> Result<(), String> {
        if self.categories.is_empty() {
            return Err(format!("it needs categories, one or more of: {}", schedule::categories().join(", ")));
        }
        for c in &self.categories {
            if !schedule::categories().contains(&c.as_str()) {
                return Err(format!("`{c}` isn't a category filters pick from; there are: {}", schedule::categories().join(", ")));
            }
        }
        schedule::check_rules(m, &self.categories, &self.rules)
    }
}

/// A group of a view's settings a template can control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    /// The categories' overrides and which are hidden.
    Categories,
    /// The filters applied.
    Filters,
    /// A plan's view range.
    Range,
    /// The phase it shows and its phase filter.
    Phase,
    /// The design options it shows.
    Options,
    /// A plan's, section's or elevation's scale.
    Scale,
    /// A plan's, section's or elevation's detail level.
    Detail,
    /// A 3D view's visual style.
    Style,
    /// The canvas background grid display settings.
    #[serde(rename = "background_grid")]
    BackgroundGrid,
    /// How a plan shows stairs, on the level below them, their own and the level above.
    Stairs,
}

impl Group {
    pub const ALL: [Group; 10] = [
        Group::Categories,
        Group::Filters,
        Group::Range,
        Group::Phase,
        Group::Options,
        Group::Scale,
        Group::Detail,
        Group::Style,
        Group::BackgroundGrid,
        Group::Stairs,
    ];
}

/// The kind of view a template is for, as Revit's are: plans (floor and ceiling), elevations and sections, or 3D views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ViewKind {
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "section")]
    Section,
    #[serde(rename = "3d")]
    ThreeD,
}

impl ViewKind {
    pub const ALL: [ViewKind; 3] = [ViewKind::Plan, ViewKind::Section, ViewKind::ThreeD];

    /// The kind view element `e` is, if it is a view a template can be for.
    pub fn of(e: &Element) -> Option<ViewKind> {
        match e {
            Element::Level(_) | Element::PlanView(_) => Some(ViewKind::Plan),
            Element::Section(_) | Element::Elevation(_) => Some(ViewKind::Section),
            Element::View3D(_) => Some(ViewKind::ThreeD),
            _ => None,
        }
    }

    /// The groups a template for this kind of view holds: a plan's view range and stair display, a 3D view's visual style,
    /// the scale, detail level and background grids of the others.
    pub fn groups(self) -> Vec<Group> {
        Group::ALL
            .into_iter()
            .filter(|g| {
                !matches!(
                    (self, g),
                    (ViewKind::Plan, Group::Style)
                        | (ViewKind::Section, Group::Range | Group::Style | Group::Stairs)
                        | (ViewKind::ThreeD, Group::Range | Group::Scale | Group::Detail | Group::BackgroundGrid | Group::Stairs)
                )
            })
            .collect()
    }
}

/// A view template: settings under a name for views to follow, the groups in `controls`, for views of `kind` (any, when it
/// says none).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewTemplate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ViewKind>,
    pub controls: BTreeSet<Group>,
    #[serde(default, skip_serializing_if = "Graphics::is_default")]
    pub graphics: Graphics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_range: Option<ViewRange>,
}

impl ViewTemplate {
    /// Whether it is sound: its graphics are a view's, without the parts that are a view's own.
    pub fn check(&self, m: &Model) -> Result<(), String> {
        if self.graphics.stories_3d.is_some() {
            return Err("stories_3d belongs to an individual 3D view".into());
        }
        if !self.graphics.structure.entire() {
            return Err("structural display belongs to an individual view".into());
        }
        if self.graphics.zoom.is_some() || self.graphics.rotation != 0. || self.graphics.zoom_fit || self.graphics.zoom_ignore {
            return Err("the initial window belongs to an individual view".into());
        }
        if self.graphics.template.is_some() || !self.graphics.elements.is_empty() {
            return Err("a template holds categories and filters; the elements and the template a view follows are its own".into());
        }
        self.graphics.check(m)?;
        if let Some(r) = &self.view_range {
            crate::view_range::range_ok("its", r, true)?;
        }
        Ok(())
    }
}

/// The view templates a new project starts with, named in `language`: three plan templates for the electrical disciplines,
/// each controlling the view's categories alone (its scale, detail and range stay the view's own). Power draws luminaires in
/// halftone behind the outlets and equipment; Lighting hides the outlets; Ceiling keeps luminaires and cable trays and hides
/// what stands on the floor or the wall. A project from before has none, unless it made them.
pub fn starter_templates(language: Language) -> BTreeMap<String, ViewTemplate> {
    let template = |hidden: &[&str], halftone: &[&str]| {
        let mut categories = BTreeMap::new();
        for c in hidden {
            categories.insert((*c).to_string(), Override { hidden: true, ..Override::default() });
        }
        for c in halftone {
            categories.insert((*c).to_string(), Override { halftone: true, ..Override::default() });
        }
        ViewTemplate {
            kind: Some(ViewKind::Plan),
            controls: BTreeSet::from([Group::Categories]),
            graphics: Graphics { categories, ..Graphics::default() },
            view_range: None,
        }
    };
    [
        (msg!("Electrical Power"), template(&[], &["lighting"])),
        (msg!("Electrical Lighting"), template(&["outlet"], &[])),
        (msg!("Electrical Ceiling"), template(&["outlet", "switch", "equipment", "dataoutlet", "voiceoutlet", "patchpanel", "rack"], &[])),
    ]
    .into_iter()
    .map(|(name, t)| (language.word(name).to_string(), t))
    .collect()
}

/// Whether the project's view filters and view templates are sound.
pub(crate) fn check_project(m: &Model) -> Result<(), String> {
    if m.view_filters.len() > MAX_FILTERS {
        return Err(format!("the project has {} view filters; it holds up to {MAX_FILTERS}", m.view_filters.len()));
    }
    if m.view_templates.len() > MAX_TEMPLATES {
        return Err(format!("the project has {} view templates; it holds up to {MAX_TEMPLATES}", m.view_templates.len()));
    }
    let named = |who: &str, n: &str| {
        if n.trim().is_empty() || n.chars().count() > MAX_NAME {
            Err(format!("{who} `{n}`: a name is 1 to {MAX_NAME} characters"))
        } else {
            Ok(())
        }
    };
    for (n, f) in &m.view_filters {
        named(ui_msg!("view filter"), n)?;
        f.check(m).map_err(|e| format!("view filter `{n}`: {e}"))?;
    }
    for (n, t) in &m.view_templates {
        named(ui_msg!("view template"), n)?;
        t.check(m).map_err(|e| format!("view template `{n}`: {e}"))?;
    }
    Ok(())
}

/// Whether changing view `old` into `new` leaves be what the view template `new` follows controls:
/// its categories, its filters, phase, design options, scale, detail level, visual style, a plan's view range and stair display.
/// (Unfollowing and changing in one go is fine.)
pub fn check_followed(m: &Model, old: &Element, new: &Element) -> Result<(), String> {
    let (Some(a), Some(b)) = (graphics_of_element(old), graphics_of_element(new)) else { return Ok(()) };
    let Some((name, t)) = b.template.as_ref().and_then(|n| Some((n, m.view_templates.get(n)?))) else { return Ok(()) };
    let follows = |what: Group, same: bool, label: &str| {
        if t.controls.contains(&what) && !same {
            return Err(format!("its {label} follow view template `{name}`; change the template, or unfollow it (`template: null`)"));
        }
        Ok(())
    };
    follows(Group::Categories, a.categories == b.categories, "categories")?;
    follows(Group::Filters, a.filters == b.filters, "filters")?;
    follows(Group::Phase, (&a.phase, &a.phase_filter) == (&b.phase, &b.phase_filter), "phase and phase filter")?;
    follows(Group::Options, a.options == b.options, "design options")?;
    follows(Group::Scale, a.scale == b.scale, "scale")?;
    follows(Group::Detail, a.detail == b.detail, "detail level")?;
    follows(Group::Style, a.style == b.style, "visual style")?;
    follows(Group::BackgroundGrid, a.background_grid == b.background_grid, "background grids")?;
    follows(Group::Stairs, a.stairs == b.stairs, "stair display")?;
    if let (Element::Level(x), Element::Level(y)) = (old, new) {
        follows(Group::Range, x.view_range == y.view_range, "view range")?;
    }
    if let (Element::PlanView(x), Element::PlanView(y)) = (old, new) {
        follows(Group::Range, x.view_range == y.view_range, "view range")?;
    }
    Ok(())
}

/// The graphics element `e` holds, if it is a view.
pub fn graphics_of_element(e: &Element) -> Option<&Graphics> {
    match e {
        Element::Level(l) => Some(&l.graphics),
        Element::PlanView(v) => Some(&v.graphics),
        Element::Section(v) | Element::Elevation(v) => Some(&v.graphics),
        Element::View3D(v) => Some(&v.graphics),
        Element::DetailView(v) => Some(&v.graphics),
        _ => None,
    }
}

/// The scale, 1 : n, view `id` is held at: its own, or its template's where that controls it, else its project units'
/// default.
pub fn scale_of(m: &Model, id: impl Key) -> f64 {
    // A rebar detail has a scale of its own, and no graphics.
    if let Some(Element::RebarDetail(rd)) = m.elements.get(id) {
        return rd.scale;
    }
    // A detail view stands at the scale it was made at, whatever a template of its parent's says.
    if let Some(Element::DetailView(v)) = m.elements.get(id) {
        return v.scale;
    }
    graphics_of(m, id).map_or_else(|| m.units.default_scale(), |g| g.resolved(m).scale_n(m.units))
}

/// The graphics view `view` holds, to change.
pub fn graphics_mut(e: &mut Element) -> Option<&mut Graphics> {
    match e {
        Element::Level(l) => Some(&mut l.graphics),
        Element::PlanView(v) => Some(&mut v.graphics),
        Element::Section(v) | Element::Elevation(v) => Some(&mut v.graphics),
        Element::View3D(v) => Some(&mut v.graphics),
        Element::DetailView(v) => Some(&mut v.graphics),
        _ => None,
    }
}

/// The graphics view `view` holds: a level's, a plan view's, a section's, an elevation's or a 3D view's. A dependent view has
/// its parent's.
pub fn graphics_of(m: &Model, view: impl Key) -> Option<&Graphics> {
    graphics_of_element(m.elements.get(m.plan_source(view))?)
}

/// What a view's graphics come to for each element of the model. Its maps are shared by its copies: a look is kept with the
/// model ([`crate::derived::Derived::look`]) and brought up to date by what an edit changed.
#[derive(Clone, Default, PartialEq)]
pub struct Look {
    pub sun: Sun,
    pub daylight: Option<Daylight>,
    hidden: Arc<BTreeSet<Id>>,
    pub wire: Arc<BTreeSet<Id>>,
    /// Layer combination used for automatic solid contacts. Zero shares the model's geometry.
    pub joins: u32,
    pub model_options_id: Option<Guid>,
    /// Only exceptions to intersection group one in this view.
    pub intersection_groups: Arc<BTreeMap<Id, u32>>,
    /// The layers of each CAD drawing it hides, by the drawing's name.
    layers: BTreeMap<String, BTreeSet<String>>,
    pub paint: Arc<BTreeMap<Id, Override>>,
    pub no_dividers: Arc<std::collections::BTreeSet<Id>>,
    /// How element `id`'s lines in subcategory `key` are drawn where the view says so of that subcategory: its row's override
    /// over its category's, under the filters and the element's own.
    pub sub_paint: Arc<BTreeMap<(Id, &'static str), Override>>,
    /// Whether what a link builds is drawn in halftone where nothing else is said of it ([`LINKED`]): each of a link's
    /// elements but those in `plain`, which the view's graphics leave as they are (what it doesn't draw).
    pub linked: bool,
    plain: Arc<BTreeSet<Id>>,
    style: VisualStyle,
    /// The section box a 3D view is cut to, its min and max corners, while it's on.
    section: Option<([f64; 3], [f64; 3])>,
    stories: Option<StoryBand>,
    story_mask: Option<Arc<StoryMask>>,
    /// A 3D view's Graphic Display Options: its edges, silhouettes and ambient shadows.
    display: crate::view3d::DisplayOptions,
    /// How it looks at an object's forms and at what detail, which their Visibility Settings read (F8).
    forms: crate::object::visibility::FormView,
    /// The parts of stairs it hides, a bit for each tag ([`StairPart::tag`]); none, those hidden unless a view shows them.
    parts_hidden: Option<u16>,
    /// What the view's rows for a curtain wall's panels and its mullions say.
    parts: [Override; 2],
    /// How far its halftone lies toward the paper: the project's.
    pub fade: Fade,
    /// Walls > Framing hidden: a framed wall's structure layer is drawn in place of its members.
    unframed: bool,
    /// The functions of walls' layers it hides, a bit each by [`WALL_LAYERS`]' order.
    hidden_functions: u8,
    /// Floors > Framing hidden: a framed floor's structure layer is drawn in place of its members.
    unframed_floors: bool,
    /// Roofs > Framing hidden: a framed roof's structure layer is drawn in place of its members.
    unframed_roofs: bool,
}

/// The bits of the stair parts graphics `g` hides; with none, those off unless shown.
fn parts_mask(g: Option<&Graphics>) -> u16 {
    STAIR_SUBS.iter().chain(RAILING_SUBS.iter()).enumerate().fold(0u16, |mask, (i, key)| {
        let hidden = g.map_or_else(|| off_unless_shown(key), |g| g.hides(key));
        if hidden { mask | (1 << (i + 1)) } else { mask }
    })
}

/// The key of the row in Visibility/Graphics and Object Styles a part of a curtain wall is under.
pub fn part_row(kind: crate::curtain::PartKind) -> &'static str {
    match kind {
        crate::curtain::PartKind::Panel => CURTAIN_PARTS[0],
        crate::curtain::PartKind::Mullion => CURTAIN_PARTS[1],
    }
}

/// How far toward the paper halftone draws, percent, until the project says otherwise ([`Model::halftone`]): halfway.
pub const HALFTONE: u8 = 50;

pub(crate) fn default_halftone() -> u8 {
    HALFTONE
}

pub(crate) fn is_default_halftone(v: &u8) -> bool {
    *v == HALFTONE
}

/// How far toward the paper halftone draws, percent: the project's ([`Model::halftone`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fade(pub u8);

impl Default for Fade {
    fn default() -> Fade {
        Fade(HALFTONE)
    }
}

impl Fade {
    /// Model `m`'s halftone.
    pub fn of(m: &Model) -> Fade {
        Fade(m.halftone.clamp(1, 100))
    }

    /// `c` this far toward the paper.
    pub fn apply(self, c: Rgb) -> Rgb {
        let k = u32::from(self.0.min(100));
        let toward = |v: u8| v + ((u32::from(255 - v) * k) / 100) as u8;
        Rgb(toward(c.0), toward(c.1), toward(c.2))
    }
}

/// What the view says of an element a link builds where it says nothing else: halftone, a reference.
static LINKED: std::sync::LazyLock<Override> = std::sync::LazyLock::new(|| Override { halftone: true, ..Override::default() });

/// What [`Look::with`] reads of the model besides its elements, and what it was given: a look kept with the model is of these.
#[derive(Clone)]
pub(crate) struct LookOf {
    project_layers: crate::shared::Shared<crate::project_layers::Book>,
    daylight: Option<Daylight>,
    headroom: bool,
    own: Graphics,
    phases: Vec<String>,
    phase_filters: BTreeMap<String, crate::phasing::PhaseFilter>,
    phase_overrides: BTreeMap<crate::phasing::Status, Override>,
    option_sets: BTreeMap<String, crate::phasing::OptionSet>,
    view_filters: BTreeMap<String, ViewFilter>,
    view_templates: BTreeMap<String, ViewTemplate>,
    halftone: u8,
    objects: crate::shared::Identity<BTreeMap<String, crate::object::ObjectDefinition>>,
    types: crate::shared::Identity<crate::model::Types>,
}

impl LookOf {
    pub(crate) fn of(m: &Model, own: &Graphics) -> LookOf {
        LookOf {
            own: own.clone(),
            headroom: m.model_options.model_parts(own.model_options_id).stair.headroom,
            project_layers: m.project_layers.clone(),
            daylight: m.daylight,
            phases: m.phases.clone(),
            phase_filters: m.phase_filters.clone(),
            phase_overrides: m.phase_overrides.clone(),
            option_sets: m.option_sets.clone(),
            view_filters: m.view_filters.clone(),
            view_templates: m.view_templates.clone(),
            halftone: m.halftone,
            objects: m.objects.identity(),
            types: m.types.identity(),
        }
    }

    /// Whether a look made of these is `m`'s, through `own`.
    pub(crate) fn is(&self, m: &Model, own: &Graphics) -> bool {
        self.objects.is_of(&m.objects)
            && self.types.is_of(&m.types)
            && self.own == *own
            && self.headroom == m.model_options.model_parts(own.model_options_id).stair.headroom
            && self.project_layers == m.project_layers
            && self.daylight == m.daylight
            && self.halftone == m.halftone
            && self.phases == m.phases
            && self.phase_filters == m.phase_filters
            && self.phase_overrides == m.phase_overrides
            && self.option_sets == m.option_sets
            && self.view_filters == m.view_filters
            && self.view_templates == m.view_templates
    }
}

impl Look {
    /// What the view says of element `id`: its own override, or for what a link builds, halftone.
    pub fn over(&self, id: Id) -> Option<&Override> {
        match self.paint.get(&id) {
            Some(o) => Some(o),
            None if self.linked && crate::link::is_linked(id) && !self.plain.contains(&id) && !self.hidden.contains(&id) => Some(&LINKED),
            None => None,
        }
    }

    /// Whether a plan draws only the outline of this cut or projected surface.
    pub fn no_fill(&self, id: Id, cut: bool) -> bool {
        self.paint.get(&id).and_then(|o| if cut { o.cut.no_fill } else { o.projection.no_fill }) == Some(true)
    }

    /// The resolved fill layers for the renderer, after category, filter and element precedence.
    pub fn pattern_style(&self, id: Id, cut: bool) -> Option<&Style> {
        let o = self.over(id)?;
        let s = if cut { &o.cut } else { &o.projection };
        (s.foreground.is_some() || s.background.is_some()).then_some(s)
    }

    pub fn pattern_styles(&self) -> BTreeMap<Id, [Style; 2]> {
        self.paint
            .iter()
            .filter(|(id, _)| self.pattern_style(**id, false).is_some() || self.pattern_style(**id, true).is_some())
            .map(|(id, o)| (*id, [o.projection.clone(), o.cut.clone()]))
            .collect()
    }

    /// The visibility shared by drawing and snapping. A snap reads only
    /// shows and hidden_layers. Per-element paints and divider styles
    /// are independent of both and need only be resolved for drawing.
    pub(crate) fn visibility(m: &Model, view: impl Key) -> Look {
        let mut look = graphics_of(m, view).map_or_else(
            || {
                let mut look = Look::default();
                if m.model_options.model_parts(None).stair.headroom {
                    look.parts_hidden = Some(parts_mask(None) & !(1 << StairPart::Headroom.tag()));
                }
                look
            },
            |own| Look::with(m, own),
        );
        if !m.project_layers.symbols.is_empty()
            && let Some(level) = m.plan_level(view)
        {
            let hidden = m.hidden_on_story(m.guid(level));
            if !hidden.is_empty() {
                Arc::make_mut(&mut look.hidden).extend(hidden);
            }
        }
        if let Some(Element::View3D(v)) = m.elements.get(view)
            && let Some(members) = v.document.as_ref().and_then(|d| d.members.as_ref())
        {
            Arc::make_mut(&mut look.hidden).extend(
                m.elements.iter().filter_map(|(&id, e)| (is_model(category_of(m, e)) && !members.contains(&m.guid(id))).then_some(id)),
            );
        }
        look
    }

    /// What view `view` looks like: nothing hidden or painted when it isn't a view, or has no graphics.
    pub fn of(m: &Model, view: impl Key) -> Look {
        let mut look = Self::visibility(m, view);
        crate::graphic_overrides::styles(m, m.guid(view), |id, o, hide_dividers| {
            if hide_dividers {
                Arc::make_mut(&mut look.no_dividers).insert(id);
            }
            if o == Override::default() {
                return;
            }
            let paint = Arc::make_mut(&mut look.paint);
            let over = paint.get(&id).map_or_else(|| o.clone(), |base| o.over(base));
            paint.insert(id, over);
        });
        let display = match m.elements.get(view) {
            Some(Element::View3D(v)) => v.display,
            _ => Default::default(),
        };
        use crate::object::visibility::Seen;
        let seen = match m.elements.get(m.plan_source(view)) {
            Some(Element::Level(_) | Element::PlanView(_)) => Seen::Plan,
            Some(Element::Section(v) | Element::Elevation(v)) => Seen::Along(v.looking()),
            _ => Seen::ThreeD,
        };
        let forms = crate::object::visibility::FormView { seen, ..look.forms };
        let stories = match m.elements.get(view) {
            Some(Element::View3D(v)) => v.graphics.stories_3d.and_then(|r| r.band(m)),
            _ => None,
        };
        Look { section: m.section_box(view), stories, display, forms, fade: Fade::of(m), ..look }
    }

    /// How it looks at an object's forms, and at what detail (F8).
    pub fn forms(&self) -> crate::object::visibility::FormView {
        self.forms
    }

    /// This look seeing forms as `forms` says instead.
    pub fn with_forms(self, forms: crate::object::visibility::FormView) -> Look {
        Look { forms, ..self }
    }

    /// Whether it draws a triangle or a solid whose Visibility Settings are packed as `vis`
    /// ([`crate::object::visibility::packed`]): in projection, or (`cut`) as a section's poché.
    pub fn forms_show(&self, vis: u32, cut: bool) -> bool {
        if crate::object::visibility::layer(vis).is_some_and(|f| self.hides_layer(f)) {
            return false;
        }
        match crate::object::visibility::framing(vis) {
            Some(member) if vis & crate::object::visibility::FLOOR != 0 => member != self.unframed_floors,
            Some(member) if vis & crate::object::visibility::ROOF != 0 => member != self.unframed_roofs,
            Some(member) => member != self.unframed,
            None => vis == 0 || self.forms.shows(vis, cut),
        }
    }

    /// Whether it hides walls' layers of function `f`: Walls > Finish, say, hidden.
    pub fn hides_layer(&self, f: crate::model::Function) -> bool {
        WALL_LAYERS.iter().position(|(g, _)| *g == f).is_some_and(|k| self.hidden_functions & (1 << k) != 0)
    }

    /// Whether it hides any wall layers' function: then a wall is drawn as its other layers.
    pub fn hides_layers(&self) -> bool {
        self.hidden_functions != 0
    }

    /// Whether it draws a framed wall's structure layer in place of its members: Walls > Framing hidden.
    pub fn unframed(&self) -> bool {
        self.unframed
    }

    /// Whether it draws a framed floor's structure layer in place of its members: Floors > Framing hidden.
    pub fn unframed_floors(&self) -> bool {
        self.unframed_floors
    }

    /// Whether it draws a framed roof's structure layer in place of its members: Roofs > Framing hidden.
    pub fn unframed_roofs(&self) -> bool {
        self.unframed_roofs
    }

    /// How a 3D view draws its edges and shadows: its Graphic Display Options.
    pub fn display(&self) -> crate::view3d::DisplayOptions {
        self.display
    }

    /// The volume the view is cut to. The editable box itself stays on the view.
    pub fn section_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let Some(band) = self.stories.filter(|b| b.cut) else { return self.section };
        let (mut lo, mut hi) = self.section.or_else(|| self.story_mask.as_ref()?.frame())?;
        lo[2] = lo[2].max(band.bottom);
        if let Some(top) = band.top {
            hi[2] = hi[2].min(top);
        }
        // Keep an empty intersection empty. Returning None would turn clipping off.
        // A box that only touches the story must not leave a coplanar face.
        if lo[2] == hi[2]
            && let Some((a, b)) = self.section
        {
            (lo[2], hi[2]) = (b[2], a[2]);
        }
        Some((lo, hi))
    }

    /// The elements this look and `other` show otherwise, each looked at in both, where that and the section box are all they
    /// differ in; none where they differ in what is every element's: the style, the sun, a layer of a drawing.
    pub fn differing(&self, other: &Look) -> Option<BTreeSet<Id>> {
        let every = |l: &Look| Look {
            hidden: Arc::default(),
            wire: Arc::default(),
            intersection_groups: Arc::default(),
            paint: Arc::default(),
            no_dividers: Arc::default(),
            sub_paint: Arc::default(),
            plain: Arc::default(),
            section: None,
            ..l.clone()
        };
        if every(self) != every(other) {
            return None;
        }
        /// What only one of two sets has.
        fn sets(a: &Arc<BTreeSet<Id>>, b: &Arc<BTreeSet<Id>>, out: &mut BTreeSet<Id>) {
            if !Arc::ptr_eq(a, b) {
                out.extend(a.symmetric_difference(b).copied());
            }
        }
        /// The keys two maps don't have with one value.
        fn maps<K: Ord, V: PartialEq>(a: &Arc<BTreeMap<K, V>>, b: &Arc<BTreeMap<K, V>>, id: impl Fn(&K) -> Id, out: &mut BTreeSet<Id>) {
            if !Arc::ptr_eq(a, b) {
                out.extend(a.iter().filter(|(k, v)| b.get(k) != Some(v)).map(|(k, _)| id(k)));
                out.extend(b.keys().filter(|k| !a.contains_key(k)).map(id));
            }
        }
        let mut out = BTreeSet::new();
        for (a, b) in
            [(&self.hidden, &other.hidden), (&self.wire, &other.wire), (&self.no_dividers, &other.no_dividers), (&self.plain, &other.plain)]
        {
            sets(a, b, &mut out);
        }
        maps(&self.intersection_groups, &other.intersection_groups, |id| *id, &mut out);
        maps(&self.paint, &other.paint, |id| *id, &mut out);
        maps(&self.sub_paint, &other.sub_paint, |(id, _)| *id, &mut out);
        Some(out)
    }

    /// This look with elements `gone` hidden too.
    pub fn without(&self, gone: &BTreeSet<Id>) -> Look {
        let mut look = self.clone();
        Arc::make_mut(&mut look.hidden).extend(gone.iter().copied());
        look
    }

    /// This look cut to section box `section` instead: a box being dragged, before its command runs.
    pub fn with_section_box(self, section: Option<([f64; 3], [f64; 3])>) -> Look {
        Look { section, ..self }
    }

    /// What the default 3D view looks like: as its own view's graphics say once something has changed
    /// them, else as those of a view with none (its last phase, and its sets' primary options).
    pub fn of_3d(m: &Model) -> Look {
        m.default_3d().map_or_else(|| Look::with(m, &Graphics::default()), |id| Look::of(m, id))
    }

    /// What 3D view `view` looks like: as its own graphics say when it is a 3D view (a camera view, or `{3D}` itself), else
    /// as the default 3D view looks ([`Look::of_3d`]).
    pub fn of_3d_view(m: &Model, view: Option<Id>) -> Look {
        match view {
            Some(v) if matches!(m.elements.get(v), Some(Element::View3D(_))) => Look::of(m, v),
            _ => Look::of_3d(m),
        }
    }

    /// What a view with graphics `own` looks like.
    /// ponytail: worked out on every draw; cache it per model and view if a filter on a slow field
    /// (a room's area) makes redraws slow.
    pub fn with(m: &Model, own: &Graphics) -> Look {
        let look = m.derived.look(m, own);
        // Its twin, which tests hold it to: the look made of every element.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert!(look == Look::made(m, own), "the look kept with the model isn't the one made of every element");
        }
        look
    }

    /// Whether [`Look::with`] of `m` through `own` looks at each element: not when the view has no graphics of its own and
    /// nothing in the project is phased, in an option, a mass or a link's.
    pub(crate) fn looks_at_each(m: &Model, own: &Graphics) -> bool {
        let linked = m.elements.keys().next_back().is_some_and(|id| crate::link::is_linked(*id));
        !(own.layer_combination == 0 && own.draws_as_is() && !linked && !crate::phasing::any(m) && m.rare("mass").is_empty())
    }

    /// Geometry is reusable across combinations when all occupied layers keep their groups.
    /// This also handles a combination with no exceptions overriding a nontrivial model default.
    fn intersections(m: &Model, g: &Graphics) -> (u32, Arc<BTreeMap<Id, u32>>) {
        let combinations = &m.project_layers.catalogue.combinations;
        let groups = |key| combinations.get(&key).map(|c| &c.intersection_groups).filter(|g| !g.is_empty());
        let (active, base) = (groups(g.layer_combination), groups(0));
        if active.is_none() && base.is_none() {
            return (0, Arc::default());
        }
        let same = active == base;
        let mut joins = 0;
        let mut by_owner = BTreeMap::new();
        for &id in m.elements.keys() {
            let layer = m.project_layer(id);
            let group = active.and_then(|c| c.get(&layer)).copied().unwrap_or(1);
            if group != 1 {
                by_owner.insert(id, group);
            }
            if !same && joins == 0 && group != base.and_then(|c| c.get(&layer)).copied().unwrap_or(1) {
                joins = g.layer_combination;
            }
        }
        (joins, Arc::new(by_owner))
    }

    /// What [`Look::with`] starts from: the view's own, before any element.
    fn bare(m: &Model, own: &Graphics, g: &Graphics) -> Look {
        let (joins, intersection_groups) = Self::intersections(m, own);
        let forms = crate::object::visibility::FormView { detail: g.detail, ..Default::default() };
        let mut look = Look {
            style: g.style,
            sun: g.sun,
            daylight: m.daylight,
            layers: own.layers.clone(),
            joins,
            model_options_id: own.model_options_id,
            intersection_groups,
            forms,
            parts_hidden: Some(parts_mask(Some(g))),
            fade: Fade::of(m),
            unframed: g.hides("framing"),
            hidden_functions: WALL_LAYERS
                .iter()
                .enumerate()
                .filter(|(_, (f, key))| g.hides(key) || g.structure.hides(*f))
                .fold(0, |bits, (k, _)| bits | 1 << k),
            unframed_floors: g.hides("floorframing"),
            unframed_roofs: g.hides("roofframing"),
            ..Look::default()
        };
        if m.model_options.model_parts(own.model_options_id).stair.headroom
            && !g.hides("stair")
            && !g.categories.get(StairPart::Headroom.key()).is_some_and(|o| o.hidden)
        {
            look.parts_hidden = Some(parts_mask(Some(g)) & !(1 << StairPart::Headroom.tag()));
        }
        look.parts = CURTAIN_PARTS.map(|c| g.categories.get(c).cloned().unwrap_or_default());
        look
    }

    /// [`Look::with`] made of every element.
    pub(crate) fn made(m: &Model, own: &Graphics) -> Look {
        let g = own.resolved(m);
        let mut look = Look::bare(m, own, &g);
        // Nothing to look for: no graphics of its own, and nothing in the project phased or in an option.
        if !Look::looks_at_each(m, own) {
            return look;
        }
        let each = Each::of(m, &g);
        let (mut hidden, mut paint, mut sub_paint, mut plain) = (BTreeSet::new(), BTreeMap::new(), BTreeMap::new(), BTreeSet::new());
        let mut into = Into {
            hidden: &mut hidden,
            wire: Arc::make_mut(&mut look.wire),
            paint: &mut paint,
            sub_paint: &mut sub_paint,
            plain: &mut plain,
        };
        for (&id, e) in &m.elements {
            each.put(m, &g, id, e, &mut into);
        }
        look.linked = m.elements.keys().next_back().is_some_and(|id| crate::link::is_linked(*id));
        (look.hidden, look.paint, look.sub_paint, look.plain) = (hidden.into(), paint.into(), sub_paint.into(), plain.into());
        look
    }

    /// `self`, a look through `own` of the elements `m`'s were copied from, brought up to `m`'s where `ids` changed; `looked`,
    /// whether it looked at each element. None where it can't be: it looks at each element in one and not the other, or the
    /// view applies filters, which may pick an element by what another says.
    pub(crate) fn updated(&self, m: &Model, own: &Graphics, ids: &BTreeSet<Id>, looked: bool) -> Option<Look> {
        if looked != Look::looks_at_each(m, own) {
            return None;
        }
        let (joins, intersection_groups) = Self::intersections(m, own);
        if !looked {
            return Some(Self { joins, intersection_groups, ..self.clone() });
        }
        let g = own.resolved(m);
        if !g.filters.is_empty() {
            return None;
        }
        let each = Each::of(m, &g);
        let mut look = self.clone();
        (look.joins, look.intersection_groups) = (joins, intersection_groups);
        let (hidden, paint, sub_paint, plain) = (
            Arc::make_mut(&mut look.hidden),
            Arc::make_mut(&mut look.paint),
            Arc::make_mut(&mut look.sub_paint),
            Arc::make_mut(&mut look.plain),
        );
        let wire = Arc::make_mut(&mut look.wire);
        for &id in ids {
            wire.remove(&id);
            hidden.remove(&id);
            paint.remove(&id);
            plain.remove(&id);
        }
        if !sub_paint.is_empty() {
            sub_paint.retain(|(owner, _), _| !ids.contains(owner));
        }
        let mut into = Into { hidden, wire, paint, sub_paint, plain };
        for &id in ids {
            if let Some(e) = m.elements.get(id) {
                each.put(m, &g, id, e, &mut into);
            }
        }
        look.linked = m.elements.keys().next_back().is_some_and(|id| crate::link::is_linked(*id));
        Some(look)
    }

    pub fn wire(&self, id: Id) -> bool {
        !self.wire.is_empty() && self.wire.contains(&id)
    }

    /// How the view draws surfaces in 3D.
    pub fn style(&self) -> VisualStyle {
        self.style
    }

    /// The same look in hidden line, as a section's or an elevation's picture always is, whatever its view says.
    pub fn in_hidden_line(&self) -> Look {
        Look { style: VisualStyle::HiddenLine, ..self.clone() }
    }

    /// The layers of the CAD drawing `cad` the view hides.
    pub fn hidden_layers(&self, cad: &str) -> Option<&BTreeSet<String>> {
        self.layers.get(cad)
    }

    /// Whether the view draws element `id`.
    /// Whether element `id` is drawn in halftone.
    pub fn halftone(&self, id: Id) -> bool {
        self.over(id).is_some_and(|o| o.halftone)
    }

    pub fn shows(&self, id: Id) -> bool {
        !self.hidden.contains(&id) && self.story_mask.as_ref().is_none_or(|s| s.shows(id))
    }

    /// Whether the view draws part `part` of element `id` (a stair's, by its tag; 0, the whole of it).
    pub fn shows_part(&self, id: Id, part: u8) -> bool {
        self.shows(id) && (part == 0 || self.parts_hidden.unwrap_or_else(|| parts_mask(None)) & (1u16 << part.min(15)) == 0)
    }

    /// The colour of element `id`'s fill where the view cuts it, which is `default` unless it says
    /// otherwise: what the drawing code fills the union of cut walls with.
    pub fn cut_fill(&self, id: Id, default: Rgb) -> Rgb {
        let Some(o) = self.over(id) else { return default };
        let base = if self.pattern_style(id, true).is_some() { crate::render::PAPER } else { default };
        let c = o.cut.fill.map_or(base, |[r, g, b]| Rgb(r, g, b));
        if o.halftone { self.fade.apply(c) } else { c }
    }

    /// The colour a 3D view shades element `id` in, `base` unless it says otherwise.
    pub fn surface(&self, id: Id, base: Rgb) -> Rgb {
        let Some(o) = self.over(id) else { return base };
        let c = o.projection.fill.map_or(base, |[r, g, b]| Rgb(r, g, b));
        if o.halftone { self.fade.apply(c) } else { c }
    }

    /// What the view colours point cloud `id`'s points by ([`ScanColour`]): their own colours unless it says otherwise.
    pub fn scan_colour(&self, id: Id) -> ScanColour {
        self.paint.get(&id).and_then(|o| o.scan).unwrap_or_default()
    }

    /// Whether the view fills element `id`'s surfaces with a colour of its own (its projection's fill), whatever theirs are.
    pub fn filled(&self, id: Id) -> bool {
        self.over(id).is_some_and(|o| o.projection.fill.is_some())
    }

    /// The colour of the edges of element `id`'s surfaces in a 3D view, and of what a section sees
    /// beyond its line: `base` unless a projection's line colour says otherwise, lighter in halftone.
    pub fn edge(&self, id: Id, base: Rgb) -> Rgb {
        let Some(o) = self.over(id) else { return base };
        let c = o.projection.color.map_or(base, |[r, g, b]| Rgb(r, g, b));
        if o.halftone { self.fade.apply(c) } else { c }
    }

    /// The weight and the pattern the view gives element `id`'s projection lines, where it gives them.
    pub fn projection_line(&self, id: Id) -> (Option<crate::pen::Pen>, Option<Dash>) {
        self.over(id).map_or((None, None), |o| (o.projection.weight, o.projection.dash))
    }

    /// How much of element `id`'s surface a 3D view sees through, percent.
    pub fn transparency(&self, id: Id) -> u8 {
        self.over(id).map_or(0, |o| o.transparency)
    }

    /// How far its halftone lies toward the paper.
    pub fn fade(&self) -> Fade {
        self.fade
    }

    /// Whether it changes anything.
    pub fn is_plain(&self) -> bool {
        self.stories.is_none()
            && self.hidden.is_empty()
            && self.wire.is_empty()
            && self.paint.is_empty()
            && !self.linked
            && self.parts_hidden.unwrap_or_else(|| parts_mask(None)) == 0
            && self.parts.iter().all(Override::is_empty)
    }

    /// What the view's row says of a part of a curtain wall.
    pub fn part(&self, kind: crate::curtain::PartKind) -> &Override {
        &self.parts[kind as usize]
    }

    /// Whether the view draws this part of a curtain wall, its wall being drawn.
    pub fn shows_curtain_part(&self, kind: crate::curtain::PartKind) -> bool {
        !self.part(kind).hidden
    }

    /// `base`, or the colour `pick` finds in what the view says of a part (`kind`) or else of its element, lighter if either is
    /// in halftone. A part's row goes over its wall's.
    fn coloured(&self, kind: Option<crate::curtain::PartKind>, id: Id, base: Rgb, pick: impl Fn(&Override) -> Option<[u8; 3]>) -> Rgb {
        let (part, own) = (kind.map(|k| self.part(k)), self.over(id));
        let c = part.and_then(&pick).or_else(|| own.and_then(&pick)).map_or(base, |[r, g, b]| Rgb(r, g, b));
        if part.is_some_and(|o| o.halftone) || own.is_some_and(|o| o.halftone) { self.fade.apply(c) } else { c }
    }

    /// [`Look::surface`], for what may be a part of a curtain wall.
    pub(crate) fn surface_of(&self, kind: Option<crate::curtain::PartKind>, id: Id, base: Rgb) -> Rgb {
        self.coloured(kind, id, base, |o| o.projection.fill)
    }

    /// [`Look::edge`], for what may be a part of a curtain wall.
    pub(crate) fn edge_of(&self, kind: Option<crate::curtain::PartKind>, id: Id, base: Rgb) -> Rgb {
        self.coloured(kind, id, base, |o| o.projection.color)
    }

    /// [`Look::transparency`], for what may be a part of a curtain wall: its row's, else its element's.
    pub fn transparency_of(&self, kind: Option<crate::curtain::PartKind>, id: Id) -> u8 {
        kind.map(|k| self.part(k).transparency).filter(|t| *t > 0).unwrap_or_else(|| self.transparency(id))
    }
}

/// What a look writes of each element into.
struct Into<'a> {
    hidden: &'a mut BTreeSet<Id>,
    wire: &'a mut BTreeSet<Id>,
    paint: &'a mut BTreeMap<Id, Override>,
    sub_paint: &'a mut BTreeMap<(Id, &'static str), Override>,
    plain: &'a mut BTreeSet<Id>,
}

/// What a look of a model through resolved graphics `g` asks of every element alike: the phase it shows, its phase filter,
/// and each applied filter with the elements it picks out.
struct Each<'a> {
    at: usize,
    filter: Option<&'a crate::phasing::PhaseFilter>,
    applied: Vec<(&'a Applied, BTreeSet<Id>)>,
}

impl<'a> Each<'a> {
    fn of(m: &'a Model, g: &'a Graphics) -> Each<'a> {
        // The phase it shows, as where it stands in the project's order, and how its phase filter shows each status.
        let at = g.phase.as_deref().and_then(|n| crate::phasing::index(m, n)).unwrap_or(m.phases.len().saturating_sub(1));
        let filter = g.phase_filter.as_deref().and_then(|n| m.phase_filters.get(n));
        // Each applied filter, and the elements it picks out.
        let applied: Vec<(&Applied, BTreeSet<Id>)> =
            g.filters.iter().filter_map(|a| Some((a, m.view_filters.get(&a.filter)?.matching(m)))).collect();
        Each { at, filter, applied }
    }

    /// What graphics `g` say of element `id`, `e`, written into `look`.
    fn put(&self, m: &Model, g: &Graphics, id: Id, e: &Element, look: &mut Into) {
        if m.restricted_in(id, g) {
            look.hidden.insert(id);
            return;
        }
        if g.layer_combination != 0
            && let Some(state) = m.project_layers.catalogue.combinations.get(&g.layer_combination)
            && (!state.hidden.is_empty() || !state.wireframe.is_empty())
        {
            let layer = m.project_layer(id);
            if state.hidden.contains(&layer) {
                look.hidden.insert(id);
                return;
            }
            if state.wireframe.contains(&layer) {
                look.wire.insert(id);
            }
        }
        let linked = crate::link::is_linked(id);
        let cat = category_of(m, e);
        if g.structure.excludes(m, e, cat) {
            look.hidden.insert(id);
            return;
        }
        if !drawn(cat) {
            if linked {
                look.plain.insert(id);
            }
            return;
        }
        // What isn't in its phase isn't there; what its phase filter doesn't display is hidden; what it
        // overrides is drawn as the project's override says, under whatever else the view says.
        let mut base = Override::default();
        if let Some(filter) = self.filter.filter(|f| f.renovation.is_some()) {
            let host = if let Element::Tag(t) = e {
                m.elements.get(t.host).filter(|host| matches!(host, Element::Door(_) | Element::Window(_)))
            } else {
                None
            };
            if let Some(s) = crate::phasing::status(m, host.unwrap_or(e), self.at)
                && (filter.disallows(s, e) || filter.of(s) == crate::phasing::Presentation::NotDisplayed)
            {
                look.hidden.insert(id);
                return;
            }
        }
        if let Some(status) = crate::phasing::status(m, e, self.at) {
            match self.filter.map_or(crate::phasing::Presentation::ByCategory, |f| f.of(status)) {
                crate::phasing::Presentation::NotDisplayed => {
                    look.hidden.insert(id);
                    return;
                }
                crate::phasing::Presentation::Overridden => {
                    let custom = self.filter.is_some_and(|f| f.renovation.is_some())
                        && m.project_layers
                            .overrides
                            .catalogue
                            .rules
                            .values()
                            .any(|r| !r.inactive && r.renovation_status() == Some(status));
                    if !custom {
                        base = m.phase_overrides.get(&status).cloned().unwrap_or_default()
                    }
                }
                crate::phasing::Presentation::ByCategory => {}
            }
        } else if e.params().is_some() {
            look.hidden.insert(id);
            return;
        }
        // What a link builds is a reference: halftone, under whatever the view says.
        if linked {
            base.halftone = true;
        }
        // A mass is seen through in 3D unless the view says otherwise.
        if matches!(e, Element::Mass(_)) && base.transparency == 0 {
            base.transparency = MASS_TRANSPARENCY;
        }
        // In a design option the view doesn't show, it isn't shown either.
        if !crate::phasing::option_shown(m, g, e) {
            look.hidden.insert(id);
            return;
        }
        // The category's, then each filter's from the last to the first, then the element's own.
        // A component takes what `component` says of all of them, under what its own category does.
        let all = if COMPONENTS.contains(&cat) {
            g.categories.get(COMPONENT).map_or_else(|| base.clone(), |c| c.over(&base))
        } else {
            base.clone()
        };
        let own = m.elements.guid(id).and_then(|k| g.elements.get(&k));
        // Each filter's from the last to the first, then the element's own, over `under`.
        let layered = |under: Override| {
            let mut over = under;
            for (a, _) in self.applied.iter().rev().filter(|(_, picked)| picked.contains(&id)) {
                over = a.over.over(&over);
            }
            if let Some(own) = own {
                over = own.over(&over);
            }
            over
        };
        let category = g.categories.get(cat).map_or(all.clone(), |c| c.over(&all));
        // A subcategory's row, over its category's: what its lines are drawn with where it says something.
        for s in subcategories(cat) {
            if let Some(row) = g.categories.get(s.key) {
                let o = layered(row.over(&category));
                if !o.is_empty() {
                    look.sub_paint.insert((id, s.key), o);
                }
            }
        }
        let over = layered(category);
        // A subcategory's elements go with their category, hidden.
        if over.hidden || sub(cat).is_some_and(|s| g.hides(s.parent)) {
            look.hidden.insert(id);
        } else if linked && over == *LINKED {
            // What the look says of a link's element where nothing else says otherwise: kept as a rule, not for each.
        } else if !over.is_empty() {
            look.paint.insert(id, over);
        } else if linked {
            look.plain.insert(id);
        }
    }
}
