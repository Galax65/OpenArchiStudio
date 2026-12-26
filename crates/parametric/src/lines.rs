//! Line patterns, line styles and detail lines, as Revit's Manage > Additional Settings and Annotate > Detail Line.
//!
//! A [`LinePattern`] is a sequence of graphic segments in paper or model millimetres; a [`LineStyle`]
//! is a pen, a colour and a pattern (or none, solid); a [`DetailLine`] is a line drawn in one view, in a style. Both are
//! entries of the project's library: a style names its pattern, a line its style, and a file holds their GUIDs.

use crate::curves::Curve;
use crate::language::Language;
use crate::pen::MAX_PEN;
use crate::pen::Pen;
pub use markers::Marker;
pub use markers::MarkerShape;
use openarchistudio_i18n::msg;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;

/// A piece of a repeating pattern in the pattern's own millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Segment {
    Dash(f64),
    Space(f64),
    Dot,
    /// A dot centered in a segment of this length; its diameter is the pen width.
    #[serde(rename = "dot_length")]
    DotLength(f64),
    Offset {
        length: f64,
        count: u8,
        distance: f64,
    },
    /// Frequency is the number of cycles over this segment's full length.
    Wave {
        length: f64,
        frequency: f64,
        amplitude: f64,
    },
    Zigzag {
        length: f64,
        frequency: f64,
        amplitude: f64,
    },
    /// Vector motif in local coordinates (x along the path, y to its left).
    Symbol {
        length: f64,
        strokes: Vec<[[f64; 2]; 2]>,
    },
    Text {
        length: f64,
        size: f64,
        text: String,
    },
}

/// A repeating, freely ordered sequence of graphic segments along an unchanged centerline.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(from = "StoredPattern")]
pub struct LinePattern {
    pub segments: Vec<Segment>,
    pub model_size: bool,
}

// Paper patterns stay plain arrays in project files and command results.
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum StoredPattern {
    Paper(Vec<Segment>),
    Sized { segments: Vec<Segment>, model_size: bool },
}

impl From<StoredPattern> for LinePattern {
    fn from(value: StoredPattern) -> Self {
        match value {
            StoredPattern::Paper(segments) => Self::paper(segments),
            StoredPattern::Sized { segments, model_size } => Self { segments, model_size },
        }
    }
}

impl Serialize for LinePattern {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.model_size {
            use serde::ser::SerializeStruct;
            let mut s = serializer.serialize_struct("LinePattern", 2)?;
            s.serialize_field("segments", &self.segments)?;
            s.serialize_field("model_size", &true)?;
            s.end()
        } else {
            self.segments.serialize(serializer)
        }
    }
}

/// What a line with no pattern is: not an entry, a name no pattern may take.
pub const SOLID: &str = "Solid";

/// The most segments a pattern has, and the shortest and the longest one, mm on paper.
pub const MAX_SEGMENTS: usize = 32;

pub const MIN_SEGMENT: f64 = 0.05;

pub const MAX_SEGMENT: f64 = 100.0;

pub const MAX_MODEL_SEGMENT: f64 = 100_000.0;

/// How long a dot draws, mm on paper: next to nothing, its round ends make it a dot as wide as the line.
const DOT: f64 = 0.01;

/// A pattern's repeat shorter than this, px, draws solid: dashes too small to see, and too many to draw.
const SMALLEST_REPEAT: f32 = 2.0;

impl LinePattern {
    pub fn paper(segments: Vec<Segment>) -> Self {
        Self { segments, model_size: false }
    }

    pub fn density(&self, paper: f32, model: f64) -> f32 {
        if self.model_size { model as f32 } else { paper }
    }

    /// Validate lengths and the bounded parameters of each segment in one place.
    pub fn check(&self, name: &str) -> Result<(), String> {
        let who = format!("line pattern `{name}`");
        if !(1..=MAX_SEGMENTS).contains(&self.segments.len()) {
            return Err(format!("{who}: a pattern needs 1 to {MAX_SEGMENTS} segments"));
        }
        for (i, s) in self.segments.iter().enumerate() {
            let max = if self.model_size { MAX_MODEL_SEGMENT } else { MAX_SEGMENT };
            let valid = |v: f64| (MIN_SEGMENT..=max).contains(&v);
            if !matches!(s, Segment::Dot) && !valid(s.length()) {
                return Err(format!("{who}: segment {} is {} mm; a segment is {MIN_SEGMENT} to {max} mm", i + 1, s.length()));
            }
            let bad = match s {
                Segment::Symbol { strokes, .. } => {
                    if !(1..=1024).contains(&strokes.len())
                        || strokes.iter().flatten().flatten().any(|n| !n.is_finite() || n.abs() > max * 2.)
                    {
                        return Err(format!("{who}: invalid vector symbol"));
                    }
                    false
                }
                Segment::Offset { count, distance, .. } => !(2..=9).contains(count) || !valid(*distance),
                Segment::Wave { frequency, amplitude, .. } | Segment::Zigzag { frequency, amplitude, .. } => {
                    !(frequency.is_finite() && (0.1..=100.0).contains(frequency) && valid(*amplitude))
                }
                Segment::Text { size, text, .. } => {
                    !valid(*size) || text.trim().is_empty() || text.chars().count() > 256 || text.chars().any(char::is_control)
                }
                _ => false,
            };
            if bad {
                return Err(format!(
                    "{who}: segment {}: offsets need 2–9 lines and positive spacing; waves need 0.1–100 cycles and positive amplitude; text needs 1–256 characters on one line and a size of {MIN_SEGMENT}–{MAX_SEGMENT} mm",
                    i + 1
                ));
            }
        }
        Ok(())
    }

    /// Whether the native dash renderer can draw this unchanged (including legacy dots).
    pub fn is_dash(&self) -> bool {
        !self.segments.is_empty()
            && self.segments.len().is_multiple_of(2)
            && self
                .segments
                .iter()
                .enumerate()
                .all(|(i, s)| matches!((i % 2, s), (0, Segment::Dash(_) | Segment::Dot) | (1, Segment::Space(_))))
    }

    /// Its on and off lengths, px, where a mm of paper is `px_per_mm` pixels: none when its repeat is too small to see, so
    /// it draws solid.
    pub fn dash(&self, px_per_mm: f32) -> Option<Vec<f32>> {
        if !self.is_dash() {
            return None;
        }
        let px: Vec<f32> = self
            .segments
            .iter()
            .map(|s| match s {
                Segment::Dash(l) | Segment::Space(l) => *l as f32 * px_per_mm,
                _ => DOT as f32 * px_per_mm,
            })
            .collect();
        let repeat: f32 = px.iter().sum();
        (repeat.is_finite() && repeat >= SMALLEST_REPEAT).then_some(px)
    }
}

impl Segment {
    /// The centerline distance reserved for this segment, mm on paper.
    pub fn length(&self) -> f64 {
        match self {
            Self::Dash(l) | Self::Space(l) | Self::DotLength(l) => *l,
            Self::Dot => DOT,
            Self::Symbol { length, .. }
            | Self::Offset { length, .. }
            | Self::Wave { length, .. }
            | Self::Zigzag { length, .. }
            | Self::Text { length, .. } => *length,
        }
    }
}

pub mod markers;

pub mod pattern;

/// A line style: the pen it draws in, its colour, and its pattern by name (none, solid).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineStyle {
    pub pen: Pen,
    #[serde(default)]
    pub color: [u8; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

impl LineStyle {
    /// An error saying what to fix, unless its pen is one and its pattern is one of `patterns`.
    pub fn check(&self, name: &str, patterns: &BTreeMap<String, LinePattern>) -> Result<(), String> {
        let who = format!("line style `{name}`");
        if !self.pen.is_valid() {
            return Err(format!("{who}: a line weight is a pen, 0 (a hairline) to {MAX_PEN}, not {}", self.pen.0));
        }
        if let Some(p) = &self.pattern
            && !patterns.contains_key(p)
        {
            let there: Vec<&str> = patterns.keys().map(String::as_str).collect();
            return Err(format!("{who}: there's no line pattern `{p}` (there are: {SOLID}, {})", there.join(", ")));
        }
        Ok(())
    }
}

/// The line patterns a project starts with, named in `language`: our own lengths, mm on paper.
pub fn patterns(language: Language) -> BTreeMap<String, LinePattern> {
    use Segment::{Dash as D, Dot, Space as S};
    let mut patterns: BTreeMap<String, LinePattern> = [
        (msg!("Dash"), vec![D(3.0), S(1.5)]),
        (msg!("Long Dash"), vec![D(8.0), S(2.0)]),
        (msg!("Dot"), vec![Dot, S(1.0)]),
        (msg!("Dash Dot"), vec![D(5.0), S(1.5), Dot, S(1.5)]),
        (msg!("Hidden"), vec![D(1.5), S(1.0)]),
        (msg!("Centre"), vec![D(10.0), S(1.5), D(2.0), S(1.5)]),
    ]
    .into_iter()
    .map(|(n, s)| (language.word(n).to_string(), LinePattern::paper(s)))
    .collect();
    patterns.extend(grid_patterns(language));
    patterns
}

/// The line patterns the starter grid types are drawn in, named in `language`: the standards they follow describe one
/// reading each, mm on paper.
pub fn grid_patterns(language: Language) -> BTreeMap<String, LinePattern> {
    use Segment::{Dash as D, Dot, Space as S};
    [
        (msg!("Grid - ISO Dash Dot"), vec![D(12.7), S(3.2), Dot, S(3.2)]),
        (msg!("Grid - DIN Dash Dot"), vec![D(20.0), S(4.0), Dot, S(4.0)]),
        (msg!("Grid - ASME Chain"), vec![D(20.0), S(3.0), D(5.0), S(3.0)]),
        (msg!("Grid - Architectural Chain"), vec![D(15.0), S(2.0), D(2.0), S(2.0), D(2.0), S(2.0)]),
        (msg!("Grid - Compact Dash Dot"), vec![D(6.0), S(1.5), Dot, S(1.5)]),
    ]
    .into_iter()
    .map(|(n, s)| (language.word(n).to_string(), LinePattern::paper(s)))
    .collect()
}

pub fn default_patterns() -> BTreeMap<String, LinePattern> {
    patterns(Language::English)
}

/// The style a detail line is drawn in unless told another, the first of a project's styles: in English.
pub const THIN: &str = msg!("Thin Lines");

/// The styles a stair's plan draws what shows of it and what is hidden in, unless its type names others: in English.
pub const MEDIUM: &str = msg!("Medium Lines");

pub const HIDDEN: &str = msg!("Hidden Lines");

/// The line styles a project starts with, named in `language`, black: a hairline, thin, medium and wide lines in the pens
/// of fine lines, of what's seen and of what's cut, and hidden, centre and overhead lines.
pub fn styles(language: Language) -> BTreeMap<String, LineStyle> {
    let pattern = |n: &str| Some(language.word(n).to_string());
    let style = |pen, pattern| LineStyle { pen, color: [0, 0, 0], pattern };
    [
        (msg!("Hairline"), style(Pen::HAIRLINE, None)),
        (THIN, style(Pen::FINE, None)),
        (MEDIUM, style(Pen::PROJECTION, None)),
        (msg!("Wide Lines"), style(Pen::CUT, None)),
        (HIDDEN, style(Pen(2), pattern("Hidden"))),
        (msg!("Centre Lines"), style(Pen(2), pattern("Centre"))),
        (msg!("Overhead Lines"), style(Pen(2), pattern("Dash"))),
    ]
    .into_iter()
    .map(|(n, s)| (language.word(n).to_string(), s))
    .collect()
}

pub fn default_styles() -> BTreeMap<String, LineStyle> {
    styles(Language::English)
}

/// The style a detail line is drawn in unless told another, of `styles` in `language`: Thin Lines by the name the language
/// gives it, else by its English name (the styles of a file from before they were named in a language), else whichever is a
/// thin black solid line, else the first.
pub fn default_style(styles: &BTreeMap<String, LineStyle>, language: Language) -> Option<&String> {
    let thin = LineStyle { pen: Pen::FINE, color: [0, 0, 0], pattern: None };
    [language.word(THIN), THIN]
        .into_iter()
        .find_map(|n| styles.get_key_value(n).map(|(k, _)| k))
        .or_else(|| styles.iter().find(|(_, s)| **s == thin).map(|(k, _)| k))
        .or_else(|| styles.keys().next())
}

/// The widest insulation, mm.
pub const MAX_INSULATION: f64 = 10_000.0;

/// How far apart a batt's loops are, for each mm of its width: Revit's Insulation Bulge to Width Ratio of 2.
pub const BULGE: f64 = 0.5;

/// How far each scallop of a cloud turns, degrees.
pub const SCALLOP: f64 = 150.0;

/// How many scallops of about `arc` fit a span of `len`: at least one, and at most `most + 1`, so a hostile length or arc never
/// sizes the list of cuts (a circle 5e8 mm across asked 16.8 GB of them).
pub fn scallops(len: f64, arc: f64, most: usize) -> usize {
    ((len / arc).round().max(1.0) as usize).min(most + 1)
}

/// The points a scallop gets at least, so a cloud of more scallops than the points allow is made of fewer, larger ones.
pub const SCALLOP_POINTS: usize = 8;

/// A curve's drawn points with how far along it each lies, to find a point and its way at any distance.
pub struct Walk {
    pub pts: Vec<crate::geom::P2>,
    pub along: Vec<f64>,
    pub total: f64,
}

impl Walk {
    pub fn of(c: &Curve) -> Option<Walk> {
        let pts = c.points();
        let mut along = vec![0.0];
        for w in pts.windows(2) {
            let last = along.last().copied().unwrap_or(0.0);
            along.push(last + w[0].dist(w[1]));
        }
        let total = along.last().copied().unwrap_or(0.0);
        (total > 0.0 && pts.len() >= 2).then_some(Walk { pts, along, total })
    }

    /// The point `s` along, and the way it runs there.
    pub fn at(&self, s: f64) -> (crate::geom::P2, crate::geom::P2) {
        let s = s.clamp(0.0, self.total);
        // `along` only grows: the first stretch that reaches `s`.
        let i = self.along.partition_point(|a| *a < s).min(self.along.len() - 1).max(1);
        let (a, b) = (self.pts[i - 1], self.pts[i]);
        let span = (self.along[i] - self.along[i - 1]).max(f64::MIN_POSITIVE);
        let k = ((s - self.along[i - 1]) / span).clamp(0.0, 1.0);
        (a + (b - a) * k, (b - a).unit())
    }
}

/// Batt insulation along `c`, `width` across: a line looping across it again and again, each loop the whole width tall and
/// `BULGE` times it on from the last, as a section through a roll of it is drawn.
pub fn batt(c: &Curve, width: f64) -> Vec<crate::geom::P2> {
    use crate::geom::P2;
    let Some(walk) = Walk::of(c) else { return c.points() };
    let (total, pitch) = (walk.total, width * BULGE);
    if pitch.is_nan() || pitch <= 0.0 {
        return walk.pts;
    }
    let at = |s: f64| -> (P2, P2) { walk.at(s) };
    // A prolate cycloid: across by the cosine, along by the steady run less a sine, running back over the top: a loop.
    let loops = (total / pitch).round().max(1.0);
    let pitch = total / loops;
    let steps = ((loops * 32.0) as usize).min(crate::curves::MAX_DRAWN);
    let back = pitch * 0.6;
    (0..=steps)
        .map(|k| {
            let theta = std::f64::consts::TAU * loops * k as f64 / steps as f64;
            let s = pitch * theta / std::f64::consts::TAU - back * theta.sin();
            let (p, u) = at(s);
            p + u.perp() * (width / 2.0 * theta.cos())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_too_small_to_see_draws_solid() {
        let p = LinePattern::paper(vec![Segment::Dash(1.0), Segment::Space(0.5)]);
        assert_eq!(p.dash(2.0), Some(vec![2.0, 1.0]));
        assert_eq!(p.dash(1.0), None);
        assert_eq!(p.dash(f32::INFINITY), None);
    }
}

#[cfg(test)]
mod pattern_tests;
