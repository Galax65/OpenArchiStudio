//! Page setup, and how a drawing lies on the pages it is printed on: the one function the export dialog's preview and the
//! writers share, so what the preview shows is what the file holds.
//!
//! A drawing has an extent in its own millimetres (a sheet's are paper's, a plan's the model's) and the scale it is drawn
//! at (1 : `original`; a sheet is 1 : 1). The setup picks the paper, the scale (the drawing's own, fitted to the page, or
//! one typed), the margin and where the drawing sits; [`layout`] works out the scale on paper, how many pages across and
//! down it takes, and which part of the drawing each page shows.

use crate::geom::P2;
pub use openarchistudio_parametric::export::page::*;
use serde::Deserialize;
use serde::Serialize;

/// The lowest and highest resolution of a picture made of a page, dots per inch.
pub const MIN_DPI: u32 = 36;

pub const MAX_DPI: u32 = 1200;

/// Which way up the paper is. `Auto` turns it the way the drawing is longer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    Auto,
    Landscape,
    Portrait,
}

/// The scale a drawing is printed at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// The drawing's own: a sheet at full size, a view at its view scale.
    #[default]
    Original,
    /// As large as fits the page.
    Fit,
    /// 1 : n of the drawing's millimetres.
    Custom(f64),
}

/// Which of a drawing's pages are printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Pages {
    /// The first and the last, counted from 1.
    Range([u32; 2]),
    /// Page numbers and runs of them, by commas: `1, 3, 5-7`.
    List(String),
}

/// The longest list of pages typed, in characters.
pub const MAX_PAGE_LIST: usize = 1024;

impl Pages {
    /// The page numbers it names, from 1, of `count` pages: those past the last are left out.
    pub fn numbers(&self, count: u32) -> Result<std::collections::BTreeSet<u32>, String> {
        let mut out = std::collections::BTreeSet::new();
        match self {
            Pages::Range([a, b]) if *a >= 1 && a <= b => out.extend(*a..=(*b).min(count)),
            Pages::Range([a, b]) => return Err(format!("`pages` is a first and a last page from 1, not {a} to {b}")),
            Pages::List(text) => {
                if text.chars().count() > MAX_PAGE_LIST {
                    return Err(format!("a list of pages is up to {MAX_PAGE_LIST} characters"));
                }
                let number = |s: &str| -> Result<u32, String> {
                    s.trim().parse::<u32>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("`{}` isn't a page number from 1", s.trim()))
                };
                for part in text.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                    let (a, b) = match part.split_once('-') {
                        Some((a, b)) => (number(a)?, number(b)?),
                        None => (number(part)?, number(part)?),
                    };
                    if a > b {
                        return Err(format!("`{part}` runs backwards: write it {b}-{a}"));
                    }
                    out.extend(a..=b.min(count));
                }
                if text.trim().is_empty() {
                    return Err("the list of pages is empty: type page numbers, as 1, 3, 5-7".to_string());
                }
            }
        }
        Ok(out)
    }
}

/// How a page's colours are printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Colour {
    #[default]
    Colour,
    Grey,
    /// Black and white: every ink black, every fill white unless it is dark.
    Black,
}

/// Where the drawing sits on the pages when it doesn't fill them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Centre,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    pub const ALL: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Centre,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];

    /// Across and down, each 0 (left, top), 1 (middle) or 2 (right, bottom).
    pub fn cell(self) -> (u8, u8) {
        let i = Anchor::ALL.iter().position(|a| *a == self).unwrap_or(4) as u8;
        (i % 3, i / 3)
    }
}

/// How a drawing is put on paper.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PageSetup {
    /// A paper by name (`A3`, `ARCH D`, `Letter`: [`crate::model::paper`]); none, the drawing's own (a sheet's size), or one
    /// as large as the drawing printed at its scale.
    pub paper: Option<String>,
    /// A paper of its own, width and height in mm, over `paper`.
    pub size: Option<P2>,
    pub orientation: Orientation,
    /// The blank round the edge of each page, mm.
    pub margin: f64,
    pub scale: Scale,
    pub anchor: Anchor,
    pub colour: Colour,
    /// Every line as thin as the output can draw it.
    pub hairlines: bool,
    /// Pictures made of a page (PNG, JPEG), dots per inch; none, 150. A PDF's shaded views are made at it too.
    pub dpi: Option<u32>,
    /// Which pages, counted from 1: the first and the last, or a list; none, all.
    pub pages: Option<Pages>,
    /// Only what lies inside this rectangle of the view, two opposite corners `[x1, y1, x2, y2]` in its own coordinates (a
    /// plan's model mm, a section's along its line and up, a sheet's paper mm from its bottom left); none, all of it. Every
    /// drawing format takes it, not only those of pages.
    pub region: Option<[f64; 4]>,
}

impl PageSetup {
    pub fn dpi(&self) -> u32 {
        self.dpi.unwrap_or(150).clamp(MIN_DPI, MAX_DPI)
    }
}
