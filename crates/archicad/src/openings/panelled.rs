//! Two inset panels with a projecting bead and a recessed field.
use super::*;

pub(super) fn configure(s: &mut Shape, p: &Params, frame: f64, leaf: f64) -> bool {
    if p.get("idoorpaneltype") != 58.
        || frame <= 0.
        || !s.dims["TransomHeight"].is_null()
        || !s.dims["Rail"].is_null()
        || p.get("gs_leaf_undercut") != 0.
    {
        return false;
    }
    // This profile is selected as a unit in the source. Its nominal millimetre
    // sizes become editable lengths. A taller leaf extends only the upper field.
    let stile = 120.;
    let bottom = 160.;
    let field = 505.;
    let rail = 120.;
    let border = 50.;
    let bead = 15.;
    let projection = 10.;
    let recess = 10.;
    let total: f64 = p.panels.iter().map(|r| r[1]).sum();
    let w = p.get("a") - 2. * frame;
    let h = p.get("b") - frame;
    if !(leaf > 2. * recess && h > bottom + field + 2. * rail + 2. * border)
        || p.panels.iter().any(|r| w * r[1] <= 2. * (stile + border) * total)
    {
        return false;
    }
    for (name, size) in [
        ("Stile", stile),
        ("BottomRail", bottom),
        ("LowerField", field),
        ("CrossRail", rail),
        ("TopRail", rail),
        ("Border", border),
        ("Bead", bead),
        ("Projection", projection),
        ("Recess", recess),
    ] {
        s.dims[name] = json!(size);
    }
    true
}

struct Panel {
    left: String,
    right: String,
    bottom: String,
    top: String,
}

impl Panel {
    fn inset(&self, width: &str) -> Self {
        Self {
            left: format!("{} + {width}", self.left),
            right: format!("{} - {width}", self.right),
            bottom: format!("{} + {width}", self.bottom),
            top: format!("{} - {width}", self.top),
        }
    }

    fn solid(&self, s: &mut Shape, holes: &[Panel], [from, to]: [&str; 2]) {
        let mut sketch = Vec::new();
        for p in std::iter::once(self).chain(holes) {
            let path = [[&p.left, &p.bottom], [&p.right, &p.bottom], [&p.right, &p.top], [&p.left, &p.top]];
            for i in 0..4 {
                sketch.push(json!({"start":path[i],"end":path[(i+1)%4]}));
            }
        }
        s.forms.push(json!({"plane":"xz","sketch":sketch,"from":from,"to":to,"material":PANEL}));
    }
}

pub(super) fn build(s: &mut Shape, [x, end]: [&str; 2], head: &str, y: [&str; 2]) {
    let outer = Panel { left: x.into(), right: end.into(), bottom: "0".into(), top: head.into() };
    let light = |bottom: &str, top: &str| Panel {
        left: format!("{x} + Stile"),
        right: format!("{end} - Stile"),
        bottom: bottom.into(),
        top: top.into(),
    };
    let panels =
        [light("BottomRail", "BottomRail + LowerField"), light("BottomRail + LowerField + CrossRail", &format!("{head} - TopRail"))];
    outer.solid(s, &panels, y);
    for panel in panels {
        let centre = panel.inset("Border");
        let inner = panel.inset("Bead");
        panel.solid(s, std::slice::from_ref(&inner), [BACK, "FrameFace - Depth + Leaf + Projection"]);
        inner.solid(s, std::slice::from_ref(&centre), ["FrameFace - Depth + Recess", "FrameFace - Depth + Leaf - Recess"]);
        centre.solid(s, &[], y);
    }
}
