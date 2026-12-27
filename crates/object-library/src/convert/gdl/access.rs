//! Conditions on ordinary parameter fields. Gather them during the same bounded parameter
//! script pass as VALUES, then attach them once geometry and its input budget are known.
use super::*;
mod panels;
use panels::{Layout, Rect};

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

fn page(b: &Builder, raw: &str) -> Result<Page> {
    let args = arguments(raw)?;
    let id = |s: &str| {
        let n = number(&expr::expr(b, s)?)?;
        if !(0. ..=65535.).contains(&n) || n.fract() != 0. {
            return Err("invalid page number".to_owned());
        }
        Ok(n as u32)
    };
    match args[..] {
        [one] => Ok(Page { id: id(one)?, ..Default::default() }),
        [one, parent, title, ..] => {
            let title = string(&expr::rhs(b, title)?)?;
            if title.chars().any(char::is_control) {
                return Err("unresolved page name".into());
            }
            Ok(Page { id: id(one)?, parent: id(parent)?, title: source::line(&title) })
        }
        _ => Err("unsupported page".into()),
    }
}

impl Access {
    pub(super) fn read(&mut self, b: &mut Builder, op: &str, raw: &str) -> Result<()> {
        if self.rules.len() + self.fields.len() >= 1024 {
            return Err("input rule limit".into());
        }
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
                    self.layout.note(b, op, raw, self.page.id.max(1))?;
                }
            }
            "ui_infield" | "ui_infield{2}" | "ui_infield{3}" | "ui_infield{4}" | "ui_listitem" | "ui_listitem{2}" => {
                let args = arguments_up_to(raw, 1024)?;
                let mut page = self.page.clone();
                page.id = page.id.max(1);
                let (field, rect) = match args[..] {
                    [_, list, field, _, ..] if op.starts_with("ui_listitem") => {
                        (field, self.layout.list(b, page.id, list).unwrap_or_default())
                    }
                    [field, x, y, w, h, ..] => (field, Rect::read(b, [x, y, w, h])),
                    _ => return Err("invalid input control".into()),
                };
                let name = name(b, field, matches!(op, "ui_infield{2}" | "ui_infield{3}" | "ui_listitem{2}"))?;
                if self.unknown_page {
                    page = Page::default();
                } else {
                    self.layout.visit(&page)?;
                }
                self.partial |= rect.is_none();
                self.fields.push(Field { name, page, guard: b.guard.clone(), rect, caption: String::new(), group: String::new() });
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
                if !controls
                    .iter()
                    .any(|old: &Value| ["page", "parent", "title", "caption", "group", "show"].iter().all(|&key| old[key] == control[key]))
                {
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
