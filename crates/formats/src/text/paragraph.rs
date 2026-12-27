//! Paragraphs of a text: how each is aligned, how far in its lines start and end, where its tabs stop, how far apart its
//! lines are, and where they break at a block's width. A note and an object's label are set by the same code.

use super::{Layout, MAX_RUNS, Run, TextType, note_layout};
use crate::object::Align;
use serde::Deserialize;
use serde::Serialize;

/// The most tab stops a paragraph has.
pub const MAX_TABS: usize = 64;

/// The longest indent, mm on paper.
const MAX_INDENT: f64 = 10_000.0;

/// How a paragraph of a note is set, mm on paper. It goes with the characters of the paragraph (a [`Run`]'s), the break that
/// ends it among them, so it stays on what is typed before, after and inside it. What it leaves out is the note's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paragraph {
    /// Between baselines, in capital heights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<f64>,
    /// How far in from the block's left the first line starts.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first: f64,
    /// And the lines after it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub left: f64,
    /// How far in from the block's right its lines end.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub right: f64,
    /// Where a tab takes what follows, from the block's left, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<f64>,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

impl Paragraph {
    /// An error saying what to fix, unless a paragraph can be set by it.
    pub fn check(&self, who: &str) -> Result<(), String> {
        if self.line_spacing.is_some_and(|s| !(0.5..=10.).contains(&s)) {
            return Err(format!("{who}: a paragraph's `line_spacing` is from 0.5 to 10"));
        }
        if [self.first, self.left, self.right].iter().any(|x| !(0.0..=MAX_INDENT).contains(x)) {
            return Err(format!("{who}: a paragraph's `first`, `left` and `right` are from 0 to {MAX_INDENT} mm"));
        }
        if self.tabs.len() > MAX_TABS
            || self.tabs.iter().any(|x| !(*x > 0.0 && *x <= MAX_INDENT))
            || self.tabs.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(format!("{who}: a paragraph's `tabs` are up to {MAX_TABS} stops above 0 mm, each past the one before"));
        }
        Ok(())
    }
}

/// How one paragraph is set, everything said: what [`set`] reads.
#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphLayout {
    pub align: Align,
    pub line_spacing: f64,
    /// Of its first line, of the others, and from the right.
    pub indents: [f64; 3],
    pub tabs: Vec<f64>,
}

impl ParagraphLayout {
    /// One a text of type `t` has with nothing said of it.
    pub fn plain(t: &TextType, align: Align) -> ParagraphLayout {
        ParagraphLayout { align, line_spacing: t.line_spacing, indents: [0.; 3], tabs: Vec::new() }
    }

    fn advance(&self, c: &super::Placed, x: f64) -> f64 {
        if c.ch == '\t'
            && let Some(stop) = self.tabs.iter().copied().find(|&at| at > x)
        {
            return stop - x;
        }
        c.advance
    }
}

/// How each paragraph of `text` is set: by what the first run in it that says so says, else as a text of type `t` aligned
/// by `align`. One with no character of its own, at the end, goes on as the one before.
pub fn rows(t: &TextType, text: &str, runs: &[Run], align: Align) -> Vec<ParagraphLayout> {
    let mut out: Vec<ParagraphLayout> = Vec::new();
    let mut rest = runs;
    let mut start = 0;
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let last = lines.peek().is_none();
        let end = start + line.chars().count() + usize::from(!last);
        while rest.first().is_some_and(|r| r.to <= start) {
            rest = &rest[1..];
        }
        if start == end
            && let Some(before) = out.last().cloned()
        {
            out.push(before);
            break;
        }
        let mine = || rest.iter().take_while(|r| r.from < end);
        let mut p = ParagraphLayout::plain(t, mine().find_map(|r| r.align).unwrap_or(align));
        if let Some(own) = mine().find_map(|r| r.paragraph.as_ref()) {
            p.line_spacing = own.line_spacing.unwrap_or(p.line_spacing);
            p.indents = [own.first, own.left, own.right];
            p.tabs.clone_from(&own.tabs);
        }
        out.push(p);
        start = end;
    }
    out
}

/// Whether paragraphs of a text need [`set`]: their lines break at a width, fill it, or have indents, stops or a spacing of
/// their own. Without it a text's lines stand where [`note_layout`] puts them.
pub fn needs_setting(runs: &[Run], align: Align, wrap: Option<f64>) -> bool {
    wrap.is_some() || align == Align::Justify || runs.iter().any(|r| r.paragraph.is_some() || r.align == Some(Align::Justify))
}

/// `text` in type `t` and its `runs`, its paragraphs set as `rows` say (the last for those past them) in a block `wrap` mm
/// wide, their lines broken at spaces there (none: only where the text breaks them), and `least` mm wide at least. A break
/// takes a space's place, so every character keeps its index.
pub fn set(t: &TextType, text: &str, runs: &[Run], wrap: Option<f64>, least: f64, rows: &[ParagraphLayout]) -> Layout {
    let default = ParagraphLayout::plain(t, Align::Left);
    let row = |index: usize| rows.get(index).or_else(|| rows.last()).unwrap_or(&default);
    let mut shaped = note_layout(t, text, true, runs);
    let source: Vec<char> = text.chars().collect();
    if let Some(width) = wrap {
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
                    if content && breakable_at(&source, c.index) {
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
            shaped = note_layout(t, &shown.into_iter().collect::<String>(), true, runs);
        }
    }
    let mut index = 0;
    let mut first = true;
    let mut width = wrap.unwrap_or_default().max(least);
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
            Align::Center => extra / 2.,
            Align::Right => extra,
            Align::Left | Align::Justify => 0.,
        };
        line.left += offset;
        let gaps = if p.align == Align::Justify && !last { line.chars.iter().filter(|c| c.ch == ' ').count() } else { 0 };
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
    shaped
}

/// Break after ordinary spaces and tabs. A word joiner adjacent to the
/// proposed break prevents it. Non-breaking spaces are never candidates.
pub fn breakable_at(letters: &[char], i: usize) -> bool {
    matches!(letters.get(i), Some(' ' | '\t')) && !matches!(letters.get(i + 1), Some('\u{2060}' | '\u{feff}'))
}

/// `formats` (each character's of a note's text `chars`) with `edit` done to the ones of every paragraph characters `from`
/// up to `to` are in, the break that ends each among them: what a front end's paragraph settings change.
pub fn edit_paragraphs(
    chars: &[char],
    formats: &mut [super::Format],
    (from, to): (usize, usize),
    mut edit: impl FnMut(&mut super::Format),
) {
    let (first, last) = paragraphs_of(chars, (from, to));
    formats.iter_mut().take(last).skip(first).for_each(&mut edit);
}

/// The characters of the paragraphs `from` up to `to` are in, the last one's break among them.
pub fn paragraphs_of(chars: &[char], (from, to): (usize, usize)) -> (usize, usize) {
    let (from, to) = (from.min(to).min(chars.len()), from.max(to).min(chars.len()));
    let first = chars[..from].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    // A selection that ends with a break ends in the paragraph the break ends.
    let to = if to > from { to - 1 } else { to };
    let last = chars[to..].iter().position(|c| *c == '\n').map_or(chars.len(), |i| to + i + 1);
    (first, last)
}

const _: () = assert!(MAX_TABS < MAX_RUNS);

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn run(from: usize, to: usize, paragraph: Paragraph) -> Run {
        Run { from, to, paragraph: Some(Arc::new(paragraph)), ..Default::default() }
    }

    fn shown(l: &Layout) -> Vec<String> {
        l.lines.iter().map(|l| l.chars.iter().map(|c| c.ch).collect()).collect()
    }

    #[test]
    fn a_paragraph_has_its_own_indents_stops_and_spacing_and_the_next_one_the_notes() {
        let t = TextType::default();
        let text = "one two three\nA\tB";
        let own = Paragraph { first: 5., left: 2., right: 1., line_spacing: Some(3.), tabs: vec![] };
        let runs = [run(0, 14, own), run(14, 17, Paragraph { tabs: vec![8.], ..Default::default() })];
        let rows = rows(&t, text, &runs, Align::Left);
        assert_eq!(rows.len(), 2);
        let l = set(&t, text, &runs, Some(14.), 0., &rows);
        assert!(l.lines.len() > 2, "{:?}", shown(&l));
        assert_eq!((l.lines[0].left, l.lines[1].left), (5., 2.));
        assert!((l.lines[1].top - l.lines[0].top - 3. * t.size).abs() < 1e-9);
        let last = l.lines.last().unwrap();
        assert_eq!((last.left, last.chars[2].x), (0., 8.), "the tab goes to its stop");
        // Every character keeps its place in the text, so a caret and a run stay on theirs.
        let at: Vec<usize> = l.lines.iter().flat_map(|l| l.chars.iter().map(|c| c.index)).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]) && at.last() == Some(&16));
        assert!(l.lines.iter().flat_map(|l| &l.chars).all(|c| text.chars().nth(c.index) == Some(c.ch)));
    }

    #[test]
    fn justified_lines_fill_the_block_but_the_last_and_a_text_with_nothing_said_is_set_where_it_was() {
        let t = TextType::default();
        let text = "aaa bb cccc dd eee ff";
        let l = set(&t, text, &[], Some(20.), 0., &rows(&t, text, &[], Align::Justify));
        assert!(l.lines.len() > 1);
        for line in &l.lines[..l.lines.len() - 1] {
            assert!((line.left + line.width - 20.).abs() < 1e-9, "{line:?}");
        }
        assert!(l.lines.last().unwrap().width < 20.);
        let text = "Two\nlines, one\tlong";
        assert_eq!(set(&t, text, &[], None, 0., &rows(&t, text, &[], Align::Left)), note_layout(&t, text, true, &[]));
        assert!(!needs_setting(&[], Align::Right, None));
    }

    #[test]
    fn paragraph_settings_take_the_whole_paragraphs_a_selection_touches_and_survive_edits() {
        let text: Vec<char> = "one\ntwo\nthree".chars().collect();
        assert_eq!(paragraphs_of(&text, (1, 1)), (0, 4));
        assert_eq!(paragraphs_of(&text, (0, 4)), (0, 4), "a break taken in is the first paragraph's");
        assert_eq!(paragraphs_of(&text, (5, 9)), (4, 13));
        assert_eq!(paragraphs_of(&text, (13, 13)), (8, 13));
        let mut formats = vec![Format::default(); text.len()];
        let p = Arc::new(Paragraph { left: 3., ..Default::default() });
        edit_paragraphs(&text, &mut formats, (5, 5), |f| f.paragraph = Some(p.clone()));
        let kept = remap("one\ntwo\nthree", "one\ntwo and more\nthree", &runs(&formats));
        assert_eq!((kept.len(), kept[0].from, kept[0].to), (1, 4, 17));
        assert!(check_runs("a note", &kept, 22).is_ok());
        let bad = [run(0, 2, Paragraph { tabs: vec![5., 5.], ..Default::default() })];
        assert!(check_runs("a note", &bad, 5).unwrap_err().contains("tabs"));
        // An empty paragraph at the end goes on as the one before it.
        let t = TextType::default();
        let runs = [run(0, 2, Paragraph { left: 3., ..Default::default() })];
        assert_eq!(rows(&t, "a\n", &runs, Align::Left)[1].indents, [0., 3., 0.]);
    }

    #[test]
    fn struck_out_raised_and_lowered_characters_are_drawn_so() {
        let t = TextType { strike: true, ..Default::default() };
        let l = note_layout(&t, "ab", true, &[]);
        let d = l.drawn();
        assert_eq!(d.underlines.len(), 1);
        assert!(d.underlines[0].0.1 < l.lines[0].baseline && d.underlines[0].0.1 > l.lines[0].top);
        let t = TextType::default();
        let runs = [
            Run { from: 1, to: 2, script: Some(Script::Super), ..Default::default() },
            Run { from: 2, to: 3, script: Some(Script::Sub), ..Default::default() },
        ];
        let l = note_layout(&t, "HHH", true, &runs);
        assert_eq!(l.lines[0].baseline, t.size, "the line stays as high");
        let d = l.drawn();
        let box_of = |i: usize| {
            let ys = d.fill[i].iter().flatten().map(|p| p.1);
            (ys.clone().fold(f32::INFINITY, f32::min), ys.fold(f32::NEG_INFINITY, f32::max))
        };
        let ((top, base), (up, up_base), (down, low)) = (box_of(0), box_of(1), box_of(2));
        assert!((up - top).abs() < 0.05 && up_base < base - 0.5, "{up} {top} {up_base} {base}");
        assert!(down > up && low > base + 0.3, "{down} {low} {base}");
    }
}
