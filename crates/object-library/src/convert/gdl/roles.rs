//! Graphisoft GDL Reference, General Libpart Parameters and Deprecated Global
//! Variables. The master runs in the context of the script it precedes.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Script {
    Plan = 2,
    Model = 3,
    Dialog = 4,
    Parameters = 5,
}

impl Script {
    pub(super) fn read(section: &str) -> Result<Self> {
        match section {
            "2DSC" => Ok(Self::Plan),
            "3DSC" => Ok(Self::Model),
            "UISC" => Ok(Self::Dialog),
            "VLSC" => Ok(Self::Parameters),
            _ => Err("unsupported script role".into()),
        }
    }

    pub(super) fn settings(self) -> bool {
        matches!(self, Self::Dialog | Self::Parameters)
    }

    pub(super) fn install(self, vars: &mut Variables, scale: u32, dialog: bool) {
        vars.insert("glob_script_type".into(), (self as u8).to_string());
        vars.insert("glob_structure_display".into(), "0".into());
        vars.insert("glob_seo_tool_mode".into(), "0".into());
        vars.insert("glob_preview_mode".into(), u8::from(dialog).to_string());
        vars.insert("glob_context".into(), if self == Self::Model { "3" } else { "2" }.into());
        vars.insert("glob_feedback_mode".into(), "0".into());
        // No documented fixed value in settings. Keep the existing 3D
        // approximation and report it separately from the specified defaults.
        vars.insert("glob_view_type".into(), if self == Self::Plan { "2" } else { "3" }.into());
        vars.insert("string:glob_modpar_name".into(), String::new());
        vars.insert("glob_ui_button_id".into(), "0".into());
        vars.insert("glob_scale".into(), if self.settings() { "100".into() } else { scale.to_string() });
    }
}

pub(super) const STRAIGHT_WALL: &[&str] = &["wido_orig_dist", "wall_incl", "wall_flipped", "wall_skins_number"];
pub(super) const VIEW_GLOBALS: &[&str] = &[
    "glob_context",
    "glob_seo_tool_mode",
    "glob_feedback_mode",
    "glob_preview_mode",
    "glob_view_type",
    "glob_modpar_name",
    "glob_ui_button_id",
];

/// GDL keys have already been folded to lower case. Local names can start
/// with the same prefixes as globals, including in an opening's own script.
pub(super) fn is_global(name: &str) -> bool {
    match name {
        "glob_script_type" | "glob_scale" | "glob_structure_display" => true,
        "wall_direction" | "wall_resol" | "wall_height" | "wall_bmat" => true,
        "wido_frame_thickness" | "wido_reveal_side" | "wido_sill_height" => true,
        _ if name.starts_with("glob_") => VIEW_GLOBALS.contains(&name),
        _ if name.starts_with("symb_") => SYMBOL_ATTRIBUTES.contains(&name) || PREVIEW_PLACEMENT.contains(&name),
        _ if name.starts_with("wall_") => {
            WALL_ATTRIBUTES.contains(&name) || WALL_THICKNESS.contains(&name) || STRAIGHT_WALL.contains(&name)
        }
        _ if name.starts_with("wido_") => {
            WALL_REVEAL.contains(&name)
                || PREVIEW_PLACEMENT.contains(&name)
                || STRAIGHT_WALL.contains(&name)
                || crate::Opening::reveal_globals(None).iter().any(|(key, _)| *key == name)
        }
        _ => false,
    }
}

/// Charge the source once and inspect it once for each kind of review.
/// Plan and model share the same ordinary review, as before.
#[derive(Clone, Copy, Default)]
pub(super) struct Seen(u8);

impl Seen {
    pub(super) fn first(self) -> bool {
        self.0 == 0
    }

    pub(super) fn enter(&mut self, role: Script) -> bool {
        let bit = match role {
            Script::Plan | Script::Model => 1,
            Script::Dialog => 2,
            Script::Parameters => 4,
        };
        let old = self.0;
        self.0 |= bit;
        self.0 != old
    }
}

const NOTES: [(&str, &str); 3] = [
    ("glob_scale", "uses the documented default 1:100"),
    ("glob_context", "uses the documented default 2"),
    ("glob_view_type", "approximated as 3 (3D), no active view available"),
];

#[derive(Clone, Copy, Default)]
pub(super) struct Reads(u8);

impl Reads {
    fn scan(source: &str) -> Self {
        let mut bits = 0;
        for mut line in source.split(['\r', '\n']) {
            loop {
                let end = line.find(['!', '"', '\'', '`']).unwrap_or(line.len());
                for word in words(&line[..end]) {
                    if let Some(i) = NOTES.iter().position(|(key, _)| word.eq_ignore_ascii_case(key)) {
                        bits |= 1 << i;
                    }
                }
                let Some((_, rest)) = expr::quoted(&line[end..]) else { break };
                line = rest;
            }
        }
        Self(bits)
    }
}

#[derive(Default)]
pub(super) struct Defaults {
    dialog: Reads,
    parameters: Reads,
}

impl Reviews {
    pub(super) fn note_defaults(&mut self, script: Script, source: &str) {
        let found = match self.facts(source) {
            Some(facts) => *facts.role_reads.get_or_insert_with(|| Reads::scan(source)),
            None => Reads::scan(source),
        };
        match script {
            Script::Dialog => self.defaults.dialog.0 |= found.0,
            Script::Parameters => self.defaults.parameters.0 |= found.0,
            _ => {}
        }
    }
}

impl Loaded {
    /// Settings passes discard their private drawing diagnostics. Deliver the
    /// role defaults once per conversion, before recycling any source facts.
    pub(in crate::convert) fn report_role_defaults(&self, issues: &mut Vec<String>) {
        let defaults = std::mem::take(&mut self.reviews.borrow_mut().defaults);
        for (role, reads) in [("UISC", defaults.dialog), ("VLSC", defaults.parameters)] {
            for (i, (name, note)) in NOTES.iter().enumerate() {
                if reads.0 & (1 << i) != 0 {
                    let at = issues.len() - usize::from(issues.last().is_some_and(|s| s == STATIC));
                    issues.insert(at, format!("{role}: {name} {note}"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_role_master_uses_its_caller_and_charges_the_source_once() {
        let catalog = Catalog { drawing_scale: std::num::NonZeroU32::new(50), ..Default::default() };
        let loaded = Loaded::default();
        let mut issues = Vec::new();
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let entry = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        let master = "roleCode = GLOB_SCRIPT_TYPE\nroleScale = GLOB_SCALE\nroleContext = GLOB_CONTEXT\nroleView = GLOB_VIEW_TYPE";
        scripts.by_role.insert("1DSC".into(), master.into());
        let prior = ctx.remaining;
        for (role, code, scale, context, view) in [
            ("UISC", "4", "100", "2", "3"),
            ("VLSC", "5", "100", "2", "3"),
            ("2DSC", "2", "50", "2", "2"),
            ("3DSC", "3", "50", "3", "3"),
            ("UISC", "4", "100", "2", "3"),
        ] {
            let mut b = Builder::new();
            ctx.run(&mut b, &entry, &scripts, role, Frame::default()).unwrap();
            assert_eq!(b.vars["rolecode"], code);
            assert_eq!(b.vars["rolescale"], scale);
            assert_eq!(b.vars["rolecontext"], context);
            assert_eq!(b.vars["roleview"], view);
        }
        assert_eq!(ctx.remaining, prior - master.len());
        assert_eq!(issues.iter().filter(|s| s.starts_with("glob_scale evaluated")).count(), 1);
        assert!(issues.iter().any(|s| s == "glob_scale evaluated at 1:50"));
        let mut notes = Vec::new();
        loaded.report_role_defaults(&mut notes);
        assert_eq!(notes.len(), 6);
        for role in ["UISC", "VLSC"] {
            assert!(notes.iter().any(|s| s.starts_with(role) && s.contains("glob_view_type approximated")));
        }
    }

    #[test]
    fn script_role_defaults_ignore_comments_and_do_not_pass_to_the_next_placement() {
        let loaded = Loaded::with_reviews(Some(Reviews::default()));
        loaded.reviews.borrow_mut().note_defaults(
            Script::Parameters,
            "my_glob_context = 1 ! glob_view_type\ncaption = 'GLOB_CONTEXT' + `glob_view_type` + \"GLOB_SCALE\"\nsize = GlOb_ScAlE",
        );
        let mut notes = vec![STATIC.to_owned()];
        loaded.report_role_defaults(&mut notes);
        assert_eq!(notes, ["VLSC: glob_scale uses the documented default 1:100", STATIC]);
        let next = Loaded::with_reviews(loaded.into_reviews());
        let mut notes = Vec::new();
        next.report_role_defaults(&mut notes);
        assert!(notes.is_empty());
        for name in ["glob_scale", "glob_modpar_name", "wall_mat_a", "wido_left_jamb", "wido_sill", "wall_end_thickness", "symb_pos_x"] {
            assert!(is_global(name), "{name}");
        }
        for name in ["glob_scale_step", "wall_rows", "wido_index", "symb_faces"] {
            assert!(!is_global(name), "{name}");
        }
    }
}
