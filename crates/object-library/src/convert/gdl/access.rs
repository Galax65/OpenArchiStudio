//! Conditions on ordinary parameter fields. Gather them during the same bounded parameter
//! script pass as VALUES, then attach them once geometry and its input budget are known.
use super::*;
mod panels;
use panels::{Layout, Rect, Row};

struct Rule {
    names: BTreeSet<String>,
    except: bool,
    hide: bool,
    unlock: bool,
    guard: Option<String>,
}

#[derive(Clone, Default)]
struct Page {
    id: u32,
    parent: u32,
    title: String,
}

struct Field {
    name: String,
    page: Page,
    guard: Option<String>,
    rect: Option<Rect>,
    row: Option<Row>,
    tooltip: Option<String>,
    caption: String,
    group: String,
}

#[derive(Default)]
pub(in crate::convert) struct Access {
    rules: Vec<Rule>,
    fields: Vec<Field>,
    page: Page,
    layout: Layout,
    unknown_page: bool,
    names: usize,
    pub(super) partial: bool,
}

fn name(b: &Builder, raw: &str, variable: bool) -> Result<String> {
    let own = if variable && expr::quoted(raw).is_none() { expr::key(b, raw)? } else { string(&expr::rhs(b, raw)?)? };
    if own.is_empty() || own.len() > 96 || !own.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return Err("unsupported input name".into());
    }
    Ok(own.to_lowercase())
}

/// A state-dependent or computed text must not be stored as a permanent label.
fn caption(raw: &str) -> Option<String> {
    let (text, rest) = expr::quoted(raw)?;
    (rest.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

/// A checkbox has two cells. The first forms associate them by order,
/// the later forms by value. Only a single, common caption fits a native row.
fn checkbox(op: &str, args: &[&str]) -> Option<String> {
    let cells = args.get(13..)?;
    let (a, b) = match (op, cells) {
        ("ui_infield" | "ui_infield{2}", [_, a, _, b]) => (a, b),
        ("ui_infield{3}" | "ui_infield{4}", [_, a, x, _, b, y]) if matches!((*x, *y), ("0", "1") | ("1", "0")) => (a, b),
        _ => return None,
    };
    let label = caption(a)?;
    (label == caption(b)?).then_some(label)
}

fn page(b: &Builder, raw: &str) -> Result<Page> {
    let args = arguments(raw)?;
    let id = |s: &str, allow_root: bool| {
        let n = number(&expr::expr(b, s)?)?;
        // GDL UI_PAGE uses -1 only in the parent slot to denote a top-level page.
        if allow_root && n == -1. {
            return Ok(0);
        }
        if !(0. ..=65535.).contains(&n) || n.fract() != 0. {
            return Err("invalid page number".to_owned());
        }
        Ok(n as u32)
    };
    match args[..] {
        [one] => Ok(Page { id: id(one, false)?, ..Default::default() }),
        [one, parent, title, ..] => {
            let title = string(&expr::rhs(b, title)?)?;
            if title.chars().any(char::is_control) {
                return Err("unresolved page name".into());
            }
            Ok(Page { id: id(one, false)?, parent: id(parent, true)?, title: source::line(&title) })
        }
        _ => Err("unsupported page".into()),
    }
}

impl Access {
    pub(super) fn read(&mut self, b: &mut Builder, op: &str, raw: &str) -> Result<()> {
        if self.rules.len() + self.fields.len() >= 1024 {
            return Err("input rule limit".into());
        }
        let (raw, tip) = if op.starts_with("ui_infield") || op.starts_with("ui_listitem") || matches!(op, "ui_listfield" | "ui_outfield") {
            flow::tooltip(raw)
        } else {
            (raw, None)
        };
        // An unresolved override is different from an absent tooltip.
        // Never replace an expression with the list's default or the label.
        let mut tooltip = tip.map(|text| {
            caption(text).unwrap_or_else(|| {
                self.partial = true;
                String::new()
            })
        });
        match op {
            "lock" | "unlock" | "hideparameter" => {
                let raw = raw.trim_start();
                let except = raw.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("all"))
                    && !raw[3..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
                let rest = if except { raw[3..].trim_start().trim_start_matches(',').trim_start() } else { raw };
                let names = if except && rest.is_empty() {
                    BTreeSet::new()
                } else {
                    let args = arguments_up_to(rest, 1024)?;
                    self.names += args.len();
                    if self.names > 4096 {
                        return Err("input rule name limit".into());
                    }
                    b.steps += args.len();
                    args.into_iter().map(|arg| name(b, arg, false)).collect::<Result<_>>()?
                };
                self.rules.push(Rule { names, except, hide: op == "hideparameter", unlock: op == "unlock", guard: b.guard.clone() });
            }
            "ui_page" => {
                self.page = Page::default();
                self.unknown_page = true;
                if b.guard.is_some() {
                    return Err("conditional page".into());
                }
                self.page = page(b, raw)?;
                self.layout.visit(&self.page)?;
                self.unknown_page = false;
            }
            "ui_dialog" | "ui_outfield" | "ui_groupbox" | "ui_listfield" => {
                if !self.unknown_page {
                    self.layout.note(b, op, raw, self.page.id.max(1), tooltip)?;
                }
            }
            "ui_infield" | "ui_infield{2}" | "ui_infield{3}" | "ui_infield{4}" | "ui_listitem" | "ui_listitem{2}" => {
                let args = arguments_up_to(raw, 1024)?;
                let mut page = self.page.clone();
                page.id = page.id.max(1);
                let mut row = None;
                let mut label = String::new();
                let (field, rect) = match args[..] {
                    [item, list, field, ..] if op.starts_with("ui_listitem") => {
                        self.partial |= args.len() > 6;
                        if let Some(raw) = args.get(5) {
                            if let Some(text) = caption(raw) {
                                label = text;
                            } else {
                                self.partial = true;
                            }
                        }
                        row = Row::read(b, list, item, args.get(3).copied()).ok();
                        self.partial |= row.is_none();
                        let list = row.and_then(|r| self.layout.list(page.id, r.list));
                        if tooltip.is_none() {
                            tooltip = list.and_then(|(_, tip)| tip.clone());
                        }
                        (field, list.map(|(rect, _)| *rect))
                    }
                    [field, x, y, w, h, ..] if op.starts_with("ui_infield") => {
                        if args.get(5) == Some(&"7") {
                            if let Some(text) = checkbox(op, &args) {
                                label = text;
                            } else {
                                self.partial = true;
                            }
                        }
                        (field, Rect::read(b, [x, y, w, h]))
                    }
                    _ => return Err("invalid input control".into()),
                };
                let name = if op.starts_with("ui_listitem")
                    && expr::quoted(field).is_some_and(|(text, rest)| text.is_empty() && rest.trim().is_empty())
                {
                    String::new()
                } else {
                    name(b, field, matches!(op, "ui_infield{2}" | "ui_infield{3}" | "ui_listitem{2}"))?
                };
                if self.unknown_page {
                    page = Page::default();
                } else {
                    self.layout.visit(&page)?;
                }
                self.partial |= rect.is_none();
                self.fields.push(Field { name, page, guard: b.guard.clone(), rect, row, tooltip, caption: label, group: String::new() });
            }
            _ if op.starts_with("ui_") => self.partial = true,
            _ => {}
        }
        Ok(())
    }

    fn condition(&self, b: &Builder, key: &str, hide: bool) -> Result<String> {
        let mut state = "0".to_owned();
        for rule in self.rules.iter().filter(|r| r.hide == hide && r.names.contains(key) != r.except) {
            state = match (rule.unlock, &rule.guard, state.as_str()) {
                (true, None, _) | (true, _, "0") => "0".into(),
                (false, None, _) | (false, _, "1") => "1".into(),
                (true, Some(test), "1") => flow::negated(test),
                (true, Some(test), _) => b.shared.keep(format!("and({state},not({test}))"))?,
                (false, Some(test), "0") => test.clone(),
                (false, Some(test), _) if *test == state => state,
                (false, Some(test), _) => b.shared.keep(format!("or({state},{test})"))?,
            };
        }
        Ok(state)
    }

    /// The controls may use inputs that the geometry alone did not read. Add those after
    /// the geometry, never displacing one of its inputs. Keep the two kinds of usage separate.
    pub(in crate::convert) fn apply(
        mut self,
        b: &Builder,
        def: &mut Value,
        sizes: [(&str, &str); 3],
        issues: &mut Vec<String>,
    ) -> Vec<String> {
        if self.rules.is_empty() && self.fields.is_empty() && !self.partial {
            return Vec::new();
        }
        let Some(params) = def.get_mut("parameters").and_then(Value::as_array_mut) else { return Vec::new() };
        self.partial |= self.layout.arrange(&mut self.fields);
        // Empty names are list headings and separators, never missing inputs.
        self.fields.retain(|f| !f.name.is_empty());
        let mut fields = Inputs {
            // The wall thickness already became a local when the opening was hosted.
            available: b.data["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["name"] != super::super::host::WALL)
                .filter_map(|p| Some((p["name"].as_str()?, p)))
                .collect(),
            present: params.iter().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect(),
            added: Vec::new(),
        };
        let mut index = 0;
        while index < params.len() && index < MAX_INPUTS {
            let i = index;
            index += 1;
            let Some(label) = params[i]["name"].as_str() else { continue };
            let Some(key) = sizes
                .iter()
                .find(|(_, own)| *own == label)
                .map(|(raw, _)| raw.to_lowercase())
                .or_else(|| label.strip_prefix("Input_").map(str::to_owned))
            else {
                continue;
            };
            if !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || !params[i]["formula"].is_null() {
                continue;
            }
            let mut about = json!({"id":key});
            for (hide, property) in [(false, "locked"), (true, "hidden")] {
                let condition = self.condition(b, &key, hide).and_then(|expr| fields.bind(b, &expr, params));
                match condition {
                    Ok(test) if test != "0" => about[property] = json!(test),
                    Ok(_) => {}
                    Err(_) => self.partial = true,
                }
            }
            let mut controls = Vec::new();
            for (order, field) in self.fields.iter().enumerate().filter(|(_, f)| f.name == key) {
                let page = &field.page;
                let mut control = json!({"page":page.id,"parent":page.parent,"title":page.title});
                if !field.caption.is_empty() {
                    control["caption"] = json!(field.caption);
                }
                if let Some(tip) = field.tooltip.as_ref().filter(|tip| !tip.is_empty()) {
                    control["tooltip"] = json!(tip);
                }
                if !field.group.is_empty() {
                    control["group"] = json!(field.group);
                }
                if let Some(test) = &field.guard {
                    let Ok(test) = fields.bind(b, test, params) else {
                        self.partial = true;
                        continue;
                    };
                    control["show"] = json!(test);
                }
                if !controls.iter().any(|old: &Value| {
                    ["page", "parent", "title", "caption", "group", "tooltip", "show"].iter().all(|&key| old[key] == control[key])
                }) {
                    if controls.len() >= 32 {
                        self.partial = true;
                        break;
                    }
                    control["order"] = json!(order);
                    controls.push(control);
                }
            }
            if !controls.is_empty() {
                about["controls"] = json!(controls);
            }
            if about.as_object().is_some_and(|map| map.len() > 1) {
                params[i]["input"] = about;
            }
        }
        let omitted = self
            .fields
            .iter()
            .filter(|f| {
                let size = sizes.iter().find(|(raw, _)| raw.eq_ignore_ascii_case(&f.name));
                let input = size.map_or_else(|| format!("Input_{}", f.name), |(_, name)| (*name).to_owned());
                !fields.present.contains(&input)
            })
            .count();
        if omitted != 0 {
            issues.push(format!("{omitted} controls refer to inputs outside the editable parameter set."));
        }
        if self.partial {
            issues.push("some input rules or custom controls could not be transferred".into());
        }
        fields.added
    }
}

struct Inputs<'a> {
    available: BTreeMap<&'a str, &'a Value>,
    present: BTreeSet<String>,
    added: Vec<String>,
}

impl Inputs<'_> {
    fn bind(&mut self, b: &Builder, formula: &str, params: &mut Vec<Value>) -> Result<String> {
        if matches!(formula, "0" | "1") {
            return Ok(formula.to_owned());
        }
        // The metadata pass has its own local numbering. A Value_1 from that pass
        // must never bind to a Value_1 already emitted by the drawing.
        let mut expanded = String::new();
        expand(&b.shared.list.borrow(), formula, usize::MAX, 0, &mut expanded)?;
        let mut depth = 0_usize;
        for c in expanded.chars() {
            if c == '(' {
                depth += 1;
                if depth > 32 {
                    return Err("input condition nesting limit".into());
                }
            } else if c == ')' {
                depth = depth.saturating_sub(1);
            }
        }
        let missing: BTreeSet<_> = words(&expanded)
            .filter(|word| !self.present.contains(*word) && (word.starts_with("Input_") || self.available.contains_key(*word)))
            .collect();
        if self.present.len() + missing.len() > MAX_INPUTS || missing.iter().any(|name| !self.available.contains_key(*name)) {
            return Err("unavailable input".into());
        }
        for name in missing {
            params.push(self.available[name].clone());
            self.present.insert(name.to_owned());
            self.added.push(name.to_owned());
        }
        Ok(expanded)
    }
}

fn expand(locals: &[(String, String)], formula: &str, before: usize, depth: usize, out: &mut String) -> Result<()> {
    if depth > 24 {
        return Err("input condition nesting limit".into());
    }
    for piece in formula.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_') {
        let word = piece.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if let Some(index) = word.strip_prefix("Value_").and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) {
            let (_, expr) = locals.get(index).filter(|_| index < before).ok_or("invalid input expression")?;
            out.push('(');
            expand(locals, expr, index, depth + 1, out)?;
            out.push(')');
            out.push_str(&piece[word.len()..]);
        } else {
            out.push_str(piece);
        }
        if out.len() > 900 {
            return Err("input condition too long".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panels(ui: &str) -> Conversion {
        let entry = Entry {
            path: "Panel.gsm".into(),
            part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
            ..Entry::default()
        };
        let mut scripts = source::Scripts::default();
        for key in ["reach", "lift", "gap"] {
            scripts.scalar(key, "length", 800.).unwrap();
        }
        scripts.scalar("fixed", "yesno", 1.).unwrap();
        scripts.by_role.insert("2DSC".into(), "line2 0,0,reach,lift\nline2 0,0,gap,0".into());
        scripts.by_role.insert("VLSC".into(), "hideparameter 'reach'\nif fixed then lock 'reach'".into());
        scripts.by_role.insert("UISC".into(), ui.into());
        crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0
    }

    #[test]
    fn input_panels_split_inline_tooltips_before_layout_and_keep_list_item_precedence() {
        let ui = "ui_page 1,0,'Plan'\nui_outfield 'Reach',0,50,45,20\n\
                ui_infield 'reach',50,50,90,20 UI_TOOLTIP `Set the depth, or width`\n\
                ui_outfield 'Lift ui_tooltip here',0,20,45,20 ui_tooltip 'Altitude'\nui_infield{2} lift,50,20,90,20\n\
                ui_page 2,0,'List'\nui_listfield 4,0,0,240,100 ui_tooltip 'Default'\n\
                ui_listitem 1,4,'reach' ui_tooltip 'Custom'\nui_listitem 2,4,'gap'\nui_listitem 3,4,'lift' ui_tooltip userTip";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let controls = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"]["controls"];
        let reach = controls("Input_reach");
        assert_eq!(reach[0]["caption"], "Reach");
        assert_eq!(reach[0]["order"], 1);
        assert_eq!(reach[0]["tooltip"], "Set the depth, or width");
        assert_eq!(reach[1]["tooltip"], "Custom");
        let lift = controls("Input_lift");
        assert_eq!(lift[0]["caption"], "Lift ui_tooltip here");
        assert_eq!(lift[0]["tooltip"], "Altitude");
        assert!(lift[1]["tooltip"].is_null());
        assert_eq!(controls("Input_gap")[0]["tooltip"], "Default");
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_use_the_caption_common_to_both_checkbox_states() {
        let ui = "ui_page 1,0,'Sizes'\nui_outfield 'Other',0,0,50,18\n\
                  ui_infield{3} 'fixed',50,0,100,18,\n7,'',0,0,0,0,0,0,\n'',`Preserve width`,0,\n'',`Preserve width`,1\n\
                  ui_page 2,0,'Advanced'\nui_infield{4} 'fixed',50,0,100,18,7,'',2,1,16,16,0,0,0,'Up',1,1,'Down',0";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let field = &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_fixed").unwrap()["input"];
        assert_eq!(field["controls"][0]["caption"], "Preserve width");
        assert!(field["controls"][1]["caption"].is_null());
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_list_items_follow_ids_and_keep_group_captions_and_rules() {
        let ui = "ui_page 1,0,'Panel'\nui_listfield 4,0,0,240,100\n\
                ui_listitem 7,4,'lift'\nui_listitem 4,4,'reach',1,'','Length'\n\
                ui_listitem 2,4,'',0,'','Dimensions'\nui_listitem{2} 3,4,gap,1,'','Interval'\n\
                ui_listitem 5,4,''";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let field = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"];
        let reach = field("Input_reach");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["controls"][0]["caption"], "Length");
        assert_eq!(reach["controls"][0]["group"], "Dimensions");
        assert_eq!(reach["controls"][0]["order"], 1);
        let gap = &field("Input_gap")["controls"][0];
        assert_eq!(gap["group"], "Dimensions");
        assert_eq!(gap["caption"], "Interval");
        assert_eq!(gap["order"], 0);
        let lift = &field("Input_lift")["controls"][0];
        assert!(lift["group"].is_null());
        assert_eq!(lift["order"], 2);
        assert!(!result.issues.iter().any(|issue| issue.contains("controls refer") || issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_dynamic_item_order_does_not_drop_unrelated_captions() {
        let result = panels(
            "ui_page 1,0,'Plan'\nui_listfield 4,0,0,240,100\nui_listitem gap,4,'lift'\n\
                          ui_outfield 'Depth',0,120,45,20\nui_infield 'reach',50,120,100,20 ui_tooltip 'Depth in plan'",
        );
        let def = result.definition.unwrap();
        let reach = def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_reach").unwrap();
        assert_eq!(reach["input"]["controls"][0]["caption"], "Depth");
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_duplicate_list_ids_and_conditional_headers_cannot_change_a_label() {
        let ui = "ui_page 1,0,'Panel'\nui_listfield 4,0,0,240,100\n\
                ui_listitem 2,4,'',0,'','Dimensions'\nui_listitem 2,4,'',0,'','Other'\n\
                ui_listitem 3,4,'lift',1\nui_listfield 5,0,130,240,100\n\
                if fixed then ui_listitem 1,5,'',0,'','Conditional'\nui_listitem 3,5,'gap',1";
        let result = panels(ui);
        let def = result.definition.unwrap();
        for key in ["Input_lift", "Input_gap"] {
            let row = &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"]["controls"][0];
            assert_eq!(row["title"], "Panel");
            assert!(row["group"].is_null());
        }
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_root_parent_keeps_hierarchy_and_access_rules() {
        let result = panels(
            "root = -1\nui_page 10,root,'Dimensions'\nui_infield 'reach',100,20,80,18\n\
             ui_page 11,10,'Limits'\nui_infield 'lift',100,60,80,18\n\
             ui_page 12,-1,'More'\nui_infield 'gap',100,40,90,18",
        );
        let def = result.definition.unwrap();
        let field = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"];
        let reach = field("Input_reach");
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(reach["controls"][0]["page"], 10, "{:?}", result.issues);
        assert_eq!(reach["controls"][0]["parent"], 0);
        assert_eq!(reach["controls"][0]["title"], "Dimensions");
        let child = &field("Input_lift")["controls"][0];
        assert_eq!(child["parent"], 10);
        assert_eq!(child["title"], "Dimensions / Limits");
        assert_eq!(field("Input_gap")["controls"][0]["title"], "More");
    }

    #[test]
    fn input_panels_root_does_not_accept_invalid_page_numbers_or_parents() {
        for pair in ["-1,0", "7,-2", "7,-1.5", "7,65536"] {
            let result = panels(&format!("ui_page {pair},'Unknown'\nui_infield 'lift',100,20,80,18"));
            let def = result.definition.unwrap();
            let lift = def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_lift").unwrap();
            assert_ne!(lift["input"]["controls"][0]["title"], "Unknown", "{pair}");
            assert!(result.issues.iter().any(|issue| issue.contains("custom controls")), "{pair}");
        }
    }

    #[test]
    fn input_panels_translate_rows_groups_lists_and_pages_without_renaming_inputs() {
        let ui = "ui_page 10,0,'Details'\nui_page 2,10,'Front'\nui_groupbox 'Opening',0,0,200,120\n\
                  ui_infield 'reach',100,60,70,20\nui_outfield 'Reach',10,62,86,16\n\
                  ui_outfield 'Lift',100,20,70,15\nui_infield{2} lift,100,35,70,20\n\
                  ui_page 4,0,'Edges'\nui_listfield 8,0,0,220,190\nui_listitem 1,8,'gap',0\nui_listitem{2} 2,8,lift,0";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let field = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"];
        let reach = field("Input_reach");
        assert_eq!(reach["id"], "reach");
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(
            reach["controls"][0],
            json!({
                "page":2, "parent":10, "title":"Details / Front", "group":"Opening", "order":1, "caption":"Reach"
            }),
            "{:?}",
            result.issues
        );
        let lift = field("Input_lift");
        assert_eq!(lift["controls"][0]["order"], 0);
        assert_eq!(lift["controls"][0]["caption"], "Lift");
        assert_eq!(lift["controls"][1]["order"], 3);
        assert_eq!(field("Input_gap")["controls"][0]["order"], 2);
        assert_eq!(field("Input_gap")["controls"][0]["title"], "Edges");
    }

    #[test]
    fn input_panels_leave_ambiguous_captions_and_unresolved_positions_unassigned() {
        let result = panels(
            "ui_dialog 'Settings'\nui_outfield 'One',0,0,49,20\nui_outfield 'Two',0,0,48,20\n\
                             ui_infield 'reach',50,0,50,20\nui_infield 'lift',gap,40,50,20",
        );
        let def = result.definition.unwrap();
        let fields = def["parameters"].as_array().unwrap();
        assert_eq!(fields.len(), 4);
        let reach = fields.iter().find(|p| p["name"] == "Input_reach").unwrap();
        let control = &reach["input"]["controls"][0];
        assert_eq!(control["title"], "Settings");
        assert!(control["caption"].is_null());
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_access_gdl_keeps_a_switch_used_only_by_the_interface() {
        let entry = Entry {
            path: "Rail.gsm".into(),
            part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
            ..Entry::default()
        };
        let mut scripts = source::Scripts::default();
        scripts.scalar("span", "length", 800.).unwrap();
        scripts.scalar("detail", "yesno", 1.).unwrap();
        scripts.by_role.insert("2DSC".into(), "line2 0,0,span,0".into());
        scripts.by_role.insert("VLSC".into(), "hideparameter 'SPAN'".into());
        scripts.by_role.insert("UISC".into(), "ui_page 3, 1, 'Dimensions'\nif detail then ui_infield{2} span, 0, 0, 90, 12".into());
        let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None)));
        let def = result.definition.unwrap();
        let fields = def["parameters"].as_array().unwrap();
        assert_eq!(fields.len(), 2, "{def}");
        let span = &fields.iter().find(|p| p["name"] == "Input_span").unwrap()["input"];
        assert_eq!(span["hidden"], "1");
        assert_eq!(span["controls"][0]["show"], "Input_detail");
        assert_eq!(result.features["parameters"]["usage"]["settings"], json!(["Input_detail"]));
    }

    #[test]
    fn input_access_gdl_resolves_private_locals_and_refuses_cycles_or_excessive_growth() {
        let mut locals = vec![("Value_1".into(), "not(Input_keep)".into())];
        let mut expression = String::new();
        expand(&locals, "and(Value_1,Input_other)", usize::MAX, 0, &mut expression).unwrap();
        assert_eq!(expression, "and((not(Input_keep)),Input_other)");
        for i in 1..16 {
            locals.push((format!("Value_{}", i + 1), format!("or(Value_{i},Value_{i})")));
        }
        assert!(expand(&locals, "Value_16", usize::MAX, 0, &mut String::new()).is_err());
        locals[0].1 = "Value_1".into();
        assert!(expand(&locals, "Value_1", usize::MAX, 0, &mut String::new()).is_err());
    }
}
