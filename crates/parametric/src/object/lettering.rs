//! Fields owned by a label. A choice can reference another choice. Resolve only
//! the selected branch, once, and check references in both when loading the object.
use super::*;

impl LabelParagraph {
    pub(super) fn evaluated<'a>(&'a self, mut n: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<ParagraphLayout, String> {
        let align = n(&self.align)?.round();
        let line_spacing = n(&self.line_spacing)?;
        if !(1.0..=4.0).contains(&align) {
            return Err("its paragraph alignment must be between 1 and 4".into());
        }
        if !(0.5..=10.).contains(&line_spacing) {
            return Err("its paragraph line spacing must be between 0.5 and 10".into());
        }
        let mut length = |e| {
            let value = n(e)?;
            if value.abs() <= 1.0e9 { Ok(value) } else { Err("its paragraph offset is out of range".to_string()) }
        };
        let [first, left, right] = &self.indents;
        let indents = [length(first)?, length(left)?, length(right)?];
        let tabs = self.tabs.iter().map(length).collect::<Result<Vec<_>, _>>()?;
        Ok(ParagraphLayout { align: align as u8, line_spacing, indents, tabs })
    }
}

impl ParagraphLayout {
    fn advance(&self, c: &crate::text::Placed, x: f64) -> f64 {
        if c.ch == '\t'
            && let Some(stop) = self.tabs.iter().copied().find(|&at| at > x)
        {
            return stop - x;
        }
        c.advance
    }
}

impl LabelLayout {
    /// Wrap on spaces, retaining the original character indices and span formatting.
    /// The block's insertion point stays independent of the alignment of each paragraph.
    pub fn paragraph_layout(&self, t: &crate::text::TextType, text: &str, align: Align) -> (crate::text::Layout, f64, f64) {
        let default = ParagraphLayout { align: 1, line_spacing: t.line_spacing, indents: [0.; 3], tabs: Vec::new() };
        let row = |index: usize| self.paragraphs.get(index).or_else(|| self.paragraphs.last()).unwrap_or(&default);
        let mut shaped = crate::text::note_layout(t, text, true, &self.runs);
        let source: Vec<char> = text.chars().collect();
        if let Some(width) = self.wrap {
            let mut shown = source.clone();
            for (i, line) in shaped.lines.iter().enumerate() {
                let p = row(i);
                let [first, left, right] = p.indents;
                let mut x = first;
                let mut space = None;
                let mut content = false;
                let mut j = 0;
                while let Some(c) = line.chars.get(j) {
                    x += p.advance(c, x);
                    if matches!(c.ch, ' ' | '\t') {
                        if content && label_layout::breakable_at(&source, c.index) {
                            space = Some(j);
                        }
                    } else {
                        content = true;
                        if x > width - right
                            && let Some(k) = space.take()
                        {
                            shown[line.start + k] = '\n';
                            x = left;
                            content = false;
                            j = k + 1;
                            continue;
                        }
                    }
                    j += 1;
                }
            }
            if shown != source {
                shaped = crate::text::note_layout(t, &shown.into_iter().collect::<String>(), true, &self.runs);
            }
        }
        let mut index = 0;
        let mut first = true;
        let mut width = self.wrap.unwrap_or_default();
        let mut y = 0.;
        let mut formats = Vec::with_capacity(shaped.lines.len());
        for line in &mut shaped.lines {
            let p = row(index);
            let start = p.indents[usize::from(!first)];
            let mut x = start;
            for c in &mut line.chars {
                c.x = x;
                c.advance = p.advance(c, x);
                x += c.advance;
            }
            width = width.max(x + p.indents[2]);
            line.width = x - start;
            line.left = start;
            let size = line.baseline - line.top;
            line.top = y;
            line.baseline = y + size;
            y += p.line_spacing * size;
            first = source.get(line.end).is_none_or(|c| *c == '\n');
            formats.push((p, first));
            if first {
                index += 1;
            }
        }
        for (line, (p, last)) in shaped.lines.iter_mut().zip(formats) {
            let extra = (width - line.left - line.width - p.indents[2]).max(0.);
            let mut offset = match p.align {
                2 => extra / 2.,
                3 => extra,
                _ => 0.,
            };
            line.left += offset;
            let gaps = if p.align == 4 && !last { line.chars.iter().filter(|c| c.ch == ' ').count() } else { 0 };
            for c in &mut line.chars {
                c.x += offset;
                if c.ch == ' ' && gaps > 0 {
                    let add = extra / gaps as f64;
                    c.advance += add;
                    offset += add;
                }
            }
            if gaps > 0 {
                line.width += extra;
            }
        }
        shaped.width = width;
        shaped.height = shaped.lines.last().map_or(t.size, |line| line.baseline + 0.3 * t.size);
        let along = match align {
            Align::Left => 0.,
            Align::Center => width / 2.,
            Align::Right => width,
        };
        let down = match self.valign {
            VAlign::Top => 0.,
            VAlign::Middle => shaped.height / 2.,
            VAlign::Bottom => shaped.height,
        };
        (shaped, along, down)
    }
}

type Content = (String, Vec<crate::text::Run>, Vec<LabelPen>);

impl Label {
    fn limits(&self) -> Result<(), String> {
        let Some(o) = &self.overrides else { return Ok(()) };
        if o.run_styles.len() > crate::text::MAX_RUNS || o.run_styles.iter().any(|s| s.exprs().next().is_none()) {
            return Err("too many or empty local run styles".into());
        }
        if o.paragraphs.len() > MAX_TEXT + 1 || o.paragraphs.iter().any(|p| p.tabs.len() > MAX_TEXT) {
            return Err("too many paragraphs or tab stops".into());
        }
        if o.series.len() > 32 || o.choices.len() > 32 || o.choices.values().map(|c| c.yes.len() + c.no.len()).sum::<usize>() > 8192 {
            return Err("too many local text fields or too much conditional text".into());
        }
        Ok(())
    }

    pub(super) fn check_fields(&self, object: &ObjectDefinition) -> Result<(), String> {
        self.limits()?;
        let mut done = BTreeSet::new();
        let mut active = BTreeSet::new();
        self.check_template(&self.value, object, &mut done, &mut active)?;
        if let Some(o) = &self.overrides {
            for key in o.series.keys().chain(o.choices.keys()) {
                if !nameable(key) || object.reads(key) || o.series.contains_key(key) && o.choices.contains_key(key) {
                    return Err(format!("invalid or ambiguous local text field `{key}`"));
                }
            }
            for choice in o.choices.values() {
                self.check_template(&choice.yes, object, &mut done, &mut active)?;
                self.check_template(&choice.no, object, &mut done, &mut active)?;
            }
        }
        Ok(())
    }

    fn check_template<'a>(
        &'a self,
        value: &'a str,
        object: &ObjectDefinition,
        done: &mut BTreeSet<&'a str>,
        active: &mut BTreeSet<&'a str>,
    ) -> Result<(), String> {
        if self.overrides.is_some() && value.chars().count() > MAX_TEXT {
            return Err(format!("its text is longer than {MAX_TEXT} characters"));
        }
        for name in fields(value)? {
            if let Some(o) = &self.overrides {
                if o.series.contains_key(name) || done.contains(name) {
                    continue;
                }
                if let Some(c) = o.choices.get(name) {
                    if !active.insert(name) {
                        return Err("cyclic text choice".into());
                    }
                    self.check_template(&c.yes, object, done, active)?;
                    self.check_template(&c.no, object, done, active)?;
                    active.remove(name);
                    done.insert(name);
                    continue;
                }
            }
            if !object.reads(name) {
                return Err(format!("its text `{{{name}}}`: {}", not_a_parameter(name, &object.parameters)));
            }
        }
        Ok(())
    }

    pub(super) fn content<'a>(
        &'a self,
        object: &ObjectDefinition,
        values: &BTreeMap<String, Val>,
        copy: usize,
        mut n: impl FnMut(&'a Expr) -> Result<f64, String>,
    ) -> Result<Content, String> {
        self.limits()?;
        let mut resolved = BTreeMap::new();
        let o = self.overrides.as_deref();
        let local = o.is_some_and(|o| !o.choices.is_empty() || !o.series.is_empty());
        let values = if let Some(o) = o.filter(|_| local) {
            let mut reader = Reader {
                defs: o,
                values,
                parameters: &object.parameters,
                copy,
                n: &mut n,
                resolved: &mut resolved,
                active: BTreeSet::new(),
            };
            reader.resolve(&self.value)?;
            &resolved
        } else {
            values
        };
        let optional = o.is_some_and(|o| o.hide_empty) && self.parts.is_empty() && !fields(&self.value)?.is_empty();
        let text = if local || optional {
            said_text_in(&self.value, values, &object.parameters, false, false)?
        } else {
            label_text(self, values, &object.parameters, object.samples, object.is_paper())?
        };
        let mut runs = runs_after_fields(self, |field| said_text_in(field, values, &object.parameters, false, false))?;
        let mut pens = Vec::new();
        // Expansion can remove a whole field. Evaluate only the styles still in use.
        // An explicit edit to a run overrides the corresponding inherited formula.
        for run in &mut runs {
            let Some(id) = run.binding.take() else { continue };
            let style = o.and_then(|o| o.run_styles.get(usize::from(id))).ok_or("missing run style")?;
            if run.size.is_none()
                && let Some(size) = &style.size
            {
                let height = n(size)?;
                let limit = if self.size == LabelSize::Model { crate::model::MAX_COORD } else { 100. };
                if !(height > 0. && height <= limit) {
                    return Err(format!("its run height must be positive and at most {limit} mm"));
                }
                run.size = Some(height);
            }
            for (expr, value) in [(&style.bold, &mut run.bold), (&style.italic, &mut run.italic), (&style.underline, &mut run.underline)] {
                if value.is_none()
                    && let Some(e) = expr
                {
                    *value = Some(n(e)? != 0.);
                }
            }
            if let Some(e) = &style.pen {
                let index = n(e)?.round();
                let pen = (1.0..=255.0).contains(&index).then_some(index as u8);
                pens.push(LabelPen { from: run.from, to: run.to, pen });
            }
        }
        if !pens.is_empty() {
            runs.retain(|r| !r.format().is_empty());
        }
        Ok((text, runs, pens))
    }
}

/// Keep only the values read by the template. An object can have thousands of
/// locals and an array can show hundreds of different numbers in the same style.
struct Reader<'a, 'b> {
    defs: &'a LabelOverrides,
    values: &'b BTreeMap<String, Val>,
    parameters: &'b [Parameter],
    copy: usize,
    n: &'b mut dyn FnMut(&'a Expr) -> Result<f64, String>,
    resolved: &'b mut BTreeMap<String, Val>,
    active: BTreeSet<&'a str>,
}

impl<'a> Reader<'a, '_> {
    fn resolve(&mut self, template: &'a str) -> Result<(), String> {
        for key in fields(template)? {
            if self.resolved.contains_key(key) {
                continue;
            }
            let value = if let Some([start, step]) = self.defs.series.get(key) {
                let x = (self.n)(start)? + self.copy as f64 * (self.n)(step)?;
                if !x.is_finite() {
                    return Err("nonfinite text series".into());
                }
                Val::Number(x)
            } else if let Some(choice) = self.defs.choices.get(key) {
                if !self.active.insert(key) {
                    return Err("cyclic text choice".into());
                }
                let selected = if (self.n)(&choice.test)? != 0. { &choice.yes } else { &choice.no };
                self.resolve(selected)?;
                self.active.remove(key);
                Val::Text(said_text_in(selected, self.resolved, self.parameters, false, false)?)
            } else {
                self.values.get(key).ok_or_else(|| not_a_parameter(key, self.parameters))?.clone()
            };
            self.resolved.insert(key.to_owned(), value);
        }
        Ok(())
    }
}
