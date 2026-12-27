//! What `hosting` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;
use crate::object::Piece;
use crate::view3d::P3;

/// Where a component's object axes are in the model: `origin`, where the object's own (the datums' crossing) is, and the
/// model's directions of its x, y and z; `insertion`, its insertion point, where the planes that define the object's origin
/// cross ([`crate::object::ObjectDefinition::origin`]), which is `origin` while the datums define it. `upright` when z is the vertical,
/// as every component but one tilted with its plane is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub origin: P3,
    pub axes: [P3; 3],
    pub upright: bool,
    pub insertion: P3,
}

impl Placement {
    /// **The one placement of an object's axes in the model.** An object stands by its insertion point: `insertion`, where its
    /// axes go `axes` (x, y and z), and `origin`, the object's origin in its own axes, flipped as its pieces are where the
    /// instance is mirrored ([`crate::object::ObjectDefinition::origin`]). Its own axes' zero, the datums' crossing, is then `origin`
    /// back from the insertion point along the axes. Every way an object's pieces, marks, connectors, room point, bounds or
    /// IFC body is put in the model goes through here: a component ([`Model::component_placement`]), a door or a window in
    /// its wall ([`Model::opening_placement`]) and a nested instance in its host.
    pub fn by_origin(insertion: P3, axes: [P3; 3], upright: bool, origin: P3) -> Placement {
        if origin == [0.0; 3] {
            return Placement { origin: insertion, axes, upright, insertion };
        }
        let [a, b, c] = axes;
        let zero = std::array::from_fn(|i| insertion[i] - (origin[0] * a[i] + origin[1] * b[i] + origin[2] * c[i]));
        Placement { origin: zero, axes, upright, insertion }
    }

    /// Point `p` of the object's axes in the model's. Upright, this is to the last bit `at + (x cos - y sin, x sin + y cos,
    /// z)`, as components always were placed: the extra terms add zero.
    pub fn place(&self, p: P3) -> P3 {
        let [a, b, c] = self.axes;
        std::array::from_fn(|i| self.origin[i] + p[0] * a[i] + p[1] * b[i] + p[2] * c[i])
    }

    /// [`Placement::piece`] as the 3D view draws it: its triangles placed, its bottom and top theirs, and no outline in plan
    /// (none, and no holes), which a tilted piece would find as the hull of every triangle, for nothing.
    pub fn solid(&self, pc: &Piece) -> Piece {
        let tris: Vec<[P3; 3]> = pc.tris.iter().map(|t| t.map(|p| self.place(p))).collect();
        let (bottom, top) = tris.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
        let mut piece = Piece { tris, outline: Vec::new(), holes: Vec::new(), bottom, top, ..pc.clone() };
        piece.map_texture(|p| self.place(p), false);
        piece
    }

    /// A piece of the object's (mirrored already, if it is) where the component stands. Upright, its outline is placed and
    /// its bottom and top are its own over the origin's height; tilted, its outline is what its triangles cover seen from
    /// above (their hull) and its bottom and top theirs.
    pub fn piece(&self, pc: &Piece) -> Piece {
        let tris: Vec<[P3; 3]> = pc.tris.iter().map(|t| t.map(|p| self.place(p))).collect();
        let mut source = pc.clone();
        source.map_texture(|p| self.place(p), false);
        if self.upright {
            let base = self.origin[2];
            return Piece {
                outline: pc.outline.iter().map(|q| self.place([q.0, q.1, 0.0])).map(|p| P2(p[0], p[1])).collect(),
                holes: pc.holes.iter().map(|h| h.iter().map(|q| self.place([q.0, q.1, 0.0])).map(|p| P2(p[0], p[1])).collect()).collect(),
                bottom: base + pc.bottom,
                top: base + pc.top,
                tris,
                ..source
            };
        }
        let all = tris.iter().flatten();
        let (bottom, top) = all.clone().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
        let outline = crate::geom::hull(all.filter(|p| p.iter().all(|v| v.is_finite())).map(|p| P2(p[0], p[1])).collect());
        Piece { tris, outline, holes: Vec::new(), bottom, top, ..source }
    }
}
