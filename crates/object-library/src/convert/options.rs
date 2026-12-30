//! Read a library's own view-option dialog in each saved combination.
//! The catalog and the bounded parameter and dialog readers are shared
//! with object conversion. Only typed values and presentation data survive.
use super::*;
use openarchistudio_oas::model_options::{Choice, Field, ProjectLibrary};
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) fn describe(catalog: &Catalog, tables: &mut [ProjectLibrary<'_>], cancelled: &dyn Fn() -> bool) -> Result<()> {
    if tables.is_empty() {
        return Ok(());
    }
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let handle =
            worker().spawn_scoped(scope, || read_panels(catalog, tables, &stop)).map_err(|_| "not enough memory to read view options")?;
        while !handle.is_finished() {
            if cancelled() {
                stop.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        handle.join().map_err(|_| "could not read view options")?;
        if cancelled() {
            return Err("cancelled".into());
        }
        Ok(())
    })
}

fn read_panels(catalog: &Catalog, tables: &mut [ProjectLibrary<'_>], stop: &AtomicBool) {
    // Resolve only exact library IDs. File stems may be localized, renamed
    // or reused by a different library. Don't guess between revisions.
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for g in tables {
        groups.entry((g.library.guid.to_ascii_lowercase(), g.library.revision.to_ascii_lowercase())).or_default().push(g);
    }
    let mut indexed: BTreeMap<_, Vec<_>> = groups.keys().map(|(guid, _)| (guid.clone(), Vec::new())).collect();
    for e in &catalog.entries {
        if let Some(part) = e.part.as_ref().filter(|p| !p.guid.is_empty())
            && let Some(matches) = indexed.get_mut(&part.guid.to_ascii_lowercase())
        {
            matches.push(e);
        }
    }
    let mut steps = 16 * Builder::new().limit;
    let mut remaining = 512;
    let mut bytes = 16usize << 20;
    for ((guid, revision), group) in groups {
        if stop.load(Ordering::Relaxed) || steps == 0 || remaining == 0 || bytes == 0 {
            break;
        }
        let Some(entries) = indexed.get(&guid) else { continue };
        let mut matches = entries
            .iter()
            .copied()
            .filter(|e| revision.is_empty() || e.part.as_ref().is_some_and(|p| p.revision.eq_ignore_ascii_case(&revision)));
        let Some(entry) = matches.next() else { continue };
        if matches.next().is_some() || entry.error.is_some() {
            continue;
        }
        let Ok(defaults) = source::load(entry) else { continue };
        for g in group {
            if stop.load(Ordering::Relaxed) || steps == 0 || remaining == 0 || bytes == 0 {
                return;
            }
            remaining -= 1;
            let mut scripts = defaults.clone();
            if crate::binary::placed(g.table, &mut Part::default(), &mut scripts).is_err() {
                continue;
            }
            let mut b = Builder::new();
            b.limit = b.limit.min(steps);
            b.vars.values.clone_from(&scripts.constants);
            for (name, &(kind, x)) in &scripts.fields {
                if !name.starts_with("glob_") {
                    b.vars.insert(name.clone(), if kind == "length" { x / 1000. } else { x }.to_string());
                }
            }
            let (lists, access) = gdl::lists::told(catalog, &gdl::Loaded::default(), entry, &scripts, &mut b, gdl::lists::Mode::Library);
            steps = steps.saturating_sub(b.steps);
            let library = &mut g.library;
            for field in &mut library.fields {
                let key = field.name.to_lowercase();
                if field.rows == 0
                    && defaults.fields.get(&key).is_some_and(|&(kind, _)| kind == field.kind)
                    && let Some(list) = lists.get(&key)
                {
                    choices(field, list);
                }
            }
            access.panel(&b, library, &defaults, &lists);
            for field in &library.fields {
                let cost = field.label.len()
                    + field.group.len()
                    + field.tooltip.len()
                    + field.choices.iter().map(|option| option.label.len() + 64).sum::<usize>();
                bytes = bytes.saturating_sub(cost);
                if bytes == 0 {
                    return;
                }
            }
        }
    }
}

fn choices(field: &mut Field, list: &gdl::lists::List) {
    if list.items.is_empty() || list.range.is_some() || !field.choices.is_empty() {
        return;
    }
    let Some(now) = field.values.first() else { return };
    // Reuse object validation, unit conversion and preservation of the
    // saved value. Yes/no fields store booleans, not their ordinal numbers.
    let options = if field.kind == "yesno" {
        if list.items.iter().any(|(x, _)| !matches!(*x, 0. | 1.)) {
            return;
        }
        list.items.iter().map(|(x, _)| Value::Bool(*x != 0.)).collect()
    } else {
        let mut about = json!({});
        limit(&mut about, list, &json!({"kind":field.kind,"value":now}));
        let Value::Array(values) = about["choices"].take() else { return };
        values
    };
    field.choices = options.into_iter().zip(&list.items).map(|(value, (_, label))| Choice { value, label: source::line(label) }).collect();
    if !field.valid() {
        field.choices.clear()
    }
}

#[test]
fn library_globals_choices_use_the_native_kind_units_and_exact_saved_value() {
    fn options(kind: &str, value: Value, items: [f64; 2]) -> Vec<Value> {
        let mut field = Field { name: "Mode".into(), kind: kind.into(), values: vec![value], ..Field::default() };
        let list = gdl::lists::List { items: items.into_iter().map(|n| (n, String::new())).collect(), ..Default::default() };
        choices(&mut field, &list);
        field.choices.into_iter().map(|p| p.value).collect()
    }
    assert_eq!(options("length", json!(120.), [0.12, 0.3]), [json!(120.), json!(300.)]);
    assert_eq!(options("integer", json!(1), [1., 3.]), [json!(1), json!(3)]);
    assert_eq!(options("yesno", json!(true), [0., 1.]), [json!(false), json!(true)]);
    assert!(options("yesno", json!(true), [1., 2.]).is_empty());
    assert!(options("integer", json!(2), [1., 3.]).is_empty());
    assert!(options("integer", json!(1), [1., 3.5]).is_empty());
}

#[cfg(test)]
fn display_fields(ui: &str) -> Vec<Field> {
    let mut scripts = source::Scripts::default();
    let mut b = Builder::new();
    let mut library = openarchistudio_oas::model_options::Library::default();
    for (name, kind, n, value) in
        [("formatmode", "integer", 12., json!(12)), ("outline", "yesno", 1., json!(true)), ("paintmode", "integer", 34., json!(34))]
    {
        scripts.scalar(name, kind, n).unwrap();
        scripts.names.insert(name.into());
        b.vars.insert(name.into(), n.to_string());
        library.fields.push(Field { name: name.into(), kind: kind.into(), values: vec![value], ..Field::default() });
    }
    scripts.by_role.insert("VLSC".into(), "values 'formatmode' 12,34\nvalues 'paintmode' 12,34".into());
    scripts.by_role.insert("UISC".into(), ui.into());
    let entry = Entry { path: "Display.gsm".into(), part: Some(Part::default()), ..Entry::default() };
    let (lists, access) =
        gdl::lists::told(&Catalog::default(), &gdl::Loaded::default(), &entry, &scripts, &mut b, gdl::lists::Mode::Library);
    for f in &mut library.fields {
        if let Some(list) = lists.get(&f.name) {
            choices(f, list);
        }
    }
    access.panel(&b, &mut library, &scripts, &lists);
    assert!(library.fields.iter().all(Field::valid));
    library.fields
}

#[test]
fn library_globals_control_rows_follow_dialog_values_and_keep_image_data_out() {
    use openarchistudio_oas::model_options::Control;
    let fields = display_fields(
        "dim icons[3]\ndim captions[3]\ndim selectors[3]\n\
         icons[1]=7\nicons[2]=6\nicons[3]=9\n\
         captions[1]='Cross'\ncaptions[2]='Unused'\ncaptions[3]='Dot'\n\
         selectors[1]=34\nselectors[2]=78\nselectors[3]=12\n\
         ui_infield{3} 'formatmode',0,0,100,20,2,'Raster',9,3,20,20,18,18,icons,captions,selectors\n\
         ui_pict_pushcheckbutton{2} 'outline','Border','Raster',1,0,30,20,20 ui_tooltip 'Draw the border'\n\
         ui_pict_radiobutton{2} 'paintmode',34,'','Raster',0,60,20,20 ui_tooltip 'Stripe'\n\
         ui_pict_radiobutton{2} 'paintmode',12,'Dots','Raster',30,60,20,20",
    );
    assert_eq!(fields[0].control, Some(Control::PictureMenu));
    assert_eq!(fields[1].control, Some(Control::PictureToggle));
    assert_eq!(fields[1].label, "Border");
    assert_eq!(fields[1].tooltip, "Draw the border");
    assert_eq!(fields[2].control, Some(Control::PictureRadio));
    for (i, titles) in [(0, ["Cross", "Dot"]), (2, ["Stripe", "Dots"])] {
        assert_eq!(fields[i].choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), titles);
        assert_eq!(fields[i].choices.iter().map(|c| c.value.clone()).collect::<Vec<_>>(), [json!(34), json!(12)]);
    }
    assert_eq!(fields[0].values, [json!(12)]);
    assert!(!serde_json::to_string(&fields).unwrap().contains("Raster"));
}

#[test]
fn library_globals_control_conflicts_never_replace_a_legal_choice() {
    use openarchistudio_oas::model_options::Control;
    let fields = display_fields(
        "ui_infield{3} 'formatmode',0,0,100,20,8,'',0,0,0,0,0,0,0,'A',34,0,'B',34\n\
         ui_infield{4} 'outline',0,30,100,20,7,'',0,0,0,0,0,0,0,'Border',0,0,'Border',1\n\
         ui_infield{4} 'paintmode',0,60,100,20,8,'',0,0,0,0,0,0,0,'Fine',34,0,'Draft',12",
    );
    assert!(fields[0].control.is_none());
    assert_eq!(fields[0].choices.iter().map(|c| c.value.clone()).collect::<Vec<_>>(), [json!(12), json!(34)]);
    assert_eq!(fields[1].control, Some(Control::CheckBox));
    assert_eq!(fields[2].control, Some(Control::TextMenu));
    assert_eq!(fields[2].choices[0].value, json!(34));
}
