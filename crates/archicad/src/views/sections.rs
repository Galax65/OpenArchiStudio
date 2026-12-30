//! Section and elevation lines and the change of origin on a sheet.
use super::*;
use openarchistudio_core::{ids::Guid, model::Section};

pub(super) struct Lines {
    pub main: Vec<[f64; 4]>,
    pub far: [f64; 4],
    pub crop: [f64; 2],
}

impl Lines {
    pub(super) fn read(plane: Data<'_>) -> Result<Self> {
        let end = after_font(plane, after_text(plane, 110)? + 6)?;
        let [hi, lo] = plane.point(end + 9)?;
        require(hi > lo, "empty section height")?;
        // API_SectionSegment has separate main, marked distant area and depth
        // lines. The middle line is a style boundary inside the visible band.
        // Each line can have several pairs of points.
        let mut at = end + 104 + if plane.short(43)? == 131 { 4 } else { 0 };
        let mut line = || {
            let count = plane.int(at + 2)?;
            require(plane.short(at)? == 1 && count.is_multiple_of(2) && count <= 128, "section point table")?;
            let first = at + 6;
            at = first + 16 * count;
            plane.bytes(first, 16 * count)?;
            Ok::<_, String>((first, count))
        };
        let (first, count) = line()?;
        require(count >= 2, "empty section line")?;
        line()?;
        let (limit, n) = line()?;
        require(n == 2, "unsupported section depth line")?;
        let main = (0..count / 2).map(|i| plane.point(first + i * 32)).collect::<Result<_>>()?;
        Ok(Self { main, far: plane.point(limit)?, crop: [lo, hi] })
    }

    fn runs(&self) -> Result<Vec<(P2, P2, f64)>> {
        let [x, y, a, b] = self.far;
        let far = P2(x, y);
        let line = P2(a, b) - far;
        require(line.length() > 0.1, "empty section depth line")?;
        let along = line.unit();
        let normal = along.perp();
        let mut station = 0.;
        let mut runs = Vec::new();
        let mut flipped = false;
        for &[x, y, a, b] in &self.main {
            let (start, end) = (P2(x, y), P2(a, b));
            let width = (end - start).dot(along);
            let depth = (far - start).dot(normal);
            // Steps meet in projection. A turn in plan, a gap or a change
            // of viewing direction cannot be represented by adjacent frames.
            require(
                ((start - far).dot(along) - station).abs() < 0.1
                    && width > 0.1
                    && (end - start).dot(normal).abs() < 0.1
                    && depth.abs() > 0.1
                    && (runs.is_empty() || flipped == (depth < 0.)),
                "unsupported section contour",
            )?;
            station = (end - far).dot(along);
            // A native section looks left from its oriented line.
            flipped = depth < 0.;
            runs.push(if flipped { (end, start, -depth) } else { (start, end, depth) });
        }
        require((line.length() - station).abs() < 0.1, "section depth span")?;
        if flipped {
            runs.reverse();
        }
        Ok(runs)
    }
}

impl Project<'_> {
    // Keep the source GUID on the first piece. Additional views and their
    // placements need stable identities on a repeated import too.
    fn section_parts(&mut self, id: Id, parts: Vec<Element>) -> Result<Vec<Guid>> {
        require(!parts.is_empty(), "empty section placement")?;
        let mut inserted = Vec::new();
        for (index, part) in parts.into_iter().enumerate() {
            let key = if index == 0 {
                id
            } else {
                let guid = Guid::seeded(openarchistudio_core::import::seed(&id.to_be_bytes()), index as u64);
                native_guid(guid.as_u128()).as_u128()
            };
            if let Err(e) = self.add_paper_element(key, part) {
                for guid in inserted {
                    self.session.model_mut().elements.remove(guid);
                }
                return Err(e);
            }
            inserted.push(native_guid(key));
        }
        Ok(inserted)
    }

    pub(super) fn section_view(&mut self, id: Id, src: &SourceView, base: Id) -> Result<()> {
        let owner = self.db.one(self.db.get(base), "section-db")?;
        let lines = Lines::read(self.db.one(owner, "interior-plane")?)?;
        let model = &self.session.model;
        let name = format!("{} {}", src.code, src.name);
        // A stepped section has one marker. Project views of the same
        // source can also share its code. Keep it on the first marker and
        // retain the original code on every source view and in its name.
        let mut number = (!src.code.trim().is_empty()
            && !model.elements.values().any(|e| matches!(e, Element::Section(s) if s.number.as_ref() == Some(&src.code))))
        .then(|| src.code.clone());
        let mut parts = Vec::new();
        for (index, (start, end, depth)) in lines.runs()?.into_iter().enumerate() {
            let label = if index == 0 { name.trim().to_owned() } else { format!("{} · {}", name.trim(), index + 1) };
            let mut section = Section {
                name: model.free_view_name(&label, false),
                type_name: model.adopt_dimension_types.then(|| model.adopted_section_type_name()).flatten(),
                number: number.take(),
                start,
                end,
                near: None,
                depth: Some(depth),
                crop: Some(lines.crop),
                crop_visible: false,
                reference: None,
                mark: None,
                graphics: Default::default(),
                underlay: None,
                scope_box: None,
            };
            section.graphics.scale = Some(src.scale);
            parts.push(Element::Section(section));
        }
        let mut ids = self.section_parts(id, parts)?;
        if ids.len() > 1 {
            self.section_steps.insert(src.id, ids.split_off(1));
        }
        Ok(())
    }

    pub(super) fn section_drawing(&mut self, id: Id, vp: Viewport, origin: P2) -> Result<()> {
        require(vp.polygon.is_empty(), "nonrectangular section frame")?;
        let [lo, hi] = vp.crop.ok_or("missing section frame")?;
        let steps = self.section_steps.get(&vp.view).map_or(&[][..], Vec::as_slice);
        let mut parts = Vec::new();
        let mut left = lo.0;
        for (index, view) in std::iter::once(vp.view).chain(steps.iter().copied()).enumerate() {
            let section = self.session.model.section(view).ok_or("missing section step")?;
            // Project-file stations are measured from project zero. Native
            // section coordinates begin at the left endpoint of each run.
            let along = (section.end - section.start).unit();
            let zero = section.start.dot(along);
            let right = if index == steps.len() { hi.0 } else { hi.0.min(section.end.dot(along)) };
            if right > left {
                let at = P2(origin.0 + (left + right) * 0.5 / vp.scale, vp.at.1);
                let crop = Some([P2(left - zero, lo.1), P2(right - zero, hi.1)]);
                let mut piece = Viewport { view, at, crop, ..vp.clone() };
                // One title spans the original drawing, including all its steps.
                if !steps.is_empty() {
                    if parts.is_empty() {
                        if let Some(title) = &mut piece.title_layout {
                            title.offset.0 += vp.at.0 - at.0;
                            title.width.get_or_insert((hi.0 - lo.0) / vp.scale);
                        }
                    } else {
                        piece.title_layout = None;
                        piece.hide_title = true;
                    }
                }
                parts.push(Element::Viewport(piece));
                left = right;
            }
        }
        self.section_parts(id, parts)?;
        Ok(())
    }
}
