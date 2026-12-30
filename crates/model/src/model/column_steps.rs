//! A centred rectangular column may change section along its own height.
//! The base dimensions remain the nominal ones on the type.
use super::{Column, ColumnType, Element, Model, P2, heading, size};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnStep {
    /// Fraction of the height above the base where this section starts.
    pub from: f64,
    pub width: f64,
    pub depth: f64,
}

pub const MAX_COLUMN_STEPS: usize = 31;

impl ColumnType {
    pub fn check_steps(&self, category: &str) -> Result<(), String> {
        if self.steps.is_empty() {
            return Ok(());
        }
        if category != "column" || self.round || self.profile.is_some() {
            return Err("only a rectangular column can have section changes".into());
        }
        if self.steps.len() > MAX_COLUMN_STEPS {
            return Err(format!("a column may have up to {MAX_COLUMN_STEPS} section changes"));
        }
        let mut start = 0.;
        for step in &self.steps {
            size("column section width", step.width)?;
            size("column section depth", step.depth)?;
            if !(step.from > start && step.from < 1.) {
                return Err("column sections must start at increasing fractions between 0 and 1".into());
            }
            start = step.from;
        }
        Ok(())
    }

    pub fn envelope(&self) -> [f64; 2] {
        self.steps.iter().fold([self.width, self.depth], |[w, d], s| [w.max(s.width), d.max(s.depth)])
    }

    /// The span (bottom and top), width and depth at each successive step.
    pub fn sections(&self, bottom: f64, top: f64) -> impl Iterator<Item = (f64, f64, f64, f64)> + '_ {
        let at = move |step: &ColumnStep| bottom + (top - bottom) * step.from;
        (0..=self.steps.len()).map(move |i| {
            let (lo, width, depth) = if i == 0 {
                (bottom, self.width, self.depth)
            } else {
                let step = &self.steps[i - 1];
                (at(step), step.width, step.depth)
            };
            (lo, self.steps.get(i).map_or(top, at), width, depth)
        })
    }
}

impl Column {
    pub fn rectangle(&self, width: f64, depth: f64) -> Vec<P2> {
        let (u, w, d) = (heading(self.angle), width / 2., depth / 2.);
        [(-w, -d), (w, -d), (w, d), (-w, d)].into_iter().map(|(a, c)| self.at + u * a + u.perp() * c).collect()
    }
}

impl Model {
    /// Dimensions to a side refer to the section visible on the placement's
    /// plan. The top and base references belong to the end sections.
    pub(crate) fn column_reference_section(&self, e: &Element) -> Option<(f64, f64, f64, f64)> {
        let t = self.column_type(e).filter(|t| !t.steps.is_empty())?;
        let (lo, hi) = self.column_span(e);
        let cut = self.plan_range(e.column()?.level).cut.max(lo);
        t.sections(lo, hi).take_while(|(bottom, ..)| *bottom <= cut).last()
    }

    /// Section of the column at a horizontal cut. Its next section owns the
    /// face at a step. Callers handle visibility above and below the column.
    pub fn column_outline_at(&self, e: &Element, z: f64) -> Vec<P2> {
        if let Some(t) = self.column_type(e).filter(|t| !t.steps.is_empty())
            && let Some(col) = e.column()
        {
            let (lo, hi) = self.column_span(e);
            if let Some(step) = t.steps.iter().rev().find(|step| lo + step.from * (hi - lo) <= z) {
                return col.rectangle(step.width, step.depth);
            }
        }
        self.column_outline(e)
    }

    /// The original rectangular tiers before subtracting adjoining solids.
    /// No resolved hosts are consulted, even while cutting the hosts themselves.
    pub(crate) fn column_tiers(&self, e: &Element) -> Option<Vec<(Vec<P2>, f64, f64)>> {
        let col = e.column()?;
        let t = self.column_type(e).filter(|t| !t.steps.is_empty())?;
        let (bottom, top) = (self.column_own_base(col), self.column_own_top(col));
        Some(t.sections(bottom, top).map(|(lo, hi, w, d)| (col.rectangle(w, d), lo, hi)).collect())
    }
}
