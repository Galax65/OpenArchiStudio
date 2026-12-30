//! What a graphics card needs to draw the 3D view, and what picking needs when there is no picture to read: the scene's triangles
//! as vertices relative to the middle of what is drawn (millimetres far from the origin would overflow f32's resolution, so the
//! shader never sees them), and a bounding volume hierarchy to pick through. No graphics API is in here, so the core stays free
//! of one; the desktop's `gpu.rs` draws it. What a machine can't hold is refused with a reason, and
//! the CPU picture is drawn instead. A section box is not built in: the mesh holds all it would hold without one, and a card cuts
//! each pixel to the box, so moving a face builds nothing. Surfaces seen through come after the opaque ones (from [`Mesh::clear_from`]), as the
//! processor draws them in a pass of their own.

use super::BoxStyle;
use super::Boxed;
use super::Camera;
use super::Caps;
use super::DATUM;
use super::EDGE;
use super::LevelMarks;
use super::NEAR;
use super::P3;
use super::Scene;
use super::Surface;
use super::add;
use super::box_marks;
use super::box_style;
use super::cross;
use super::dot;
use super::level_marks;
use super::levels_in;
use super::mul;
use super::on_level;
use super::sub;
use super::surface_of;
use super::unit;
use super::weighed;
use crate::component_geometry::ComponentInstance;
use crate::geom;
use crate::geom::P2;
use crate::graphics::Look;
use crate::graphics::VisualStyle;
use crate::model::Id;
use crate::render::Rgb;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::OnceLock;

/// Ordinary material slots use 22 bits. With this bit the remaining bits address three words
/// in the vertex shader's existing lookup buffer: the slot and the unwrapped tile coordinates.
pub(super) const MAPPED: u32 = 1 << 30;
// In the material word of a mapped corner, not its offset. See gpu.wgsl.
const CYLINDER: u32 = 1 << 28;
const SPHERE: u32 = 1 << 29;

/// One vertex: 52 bytes of 32-bit words here, 40 on the card, which packs the normals and combines colour and texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// From [`Mesh::origin`], in mm.
    pub position: [f32; 3],
    /// Unit, the curve's where the surface is one, else the face's.
    pub normal: [f32; 3],
    /// Unit, the triangle's own, turned out as its corners wind: a texture lies across it.
    pub face: [f32; 3],
    /// The colour the view shades it in: red, green and blue in the low three bytes.
    pub color: u32,
    /// One more than the place of its element in [`Mesh::owners`].
    pub owner: u32,
    /// One more than its plane's number: where it changes between pixels, an edge is drawn.
    pub plane: u32,
    /// Its texture's place in [`Mesh::skins`], 0 for none, or a mapped corner in [`Mesh::instance_planes`].
    pub tex: u32,
}

/// A texture as a card looks it up (see [`texture::Sampler::at`](crate::texture::Sampler::at)): the tile's size, turn as
/// `(sin, cos)` and offset, where each level of its mip chain starts in [`Mesh::texels`], and its width and height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    pub size: [f32; 2],
    pub turn: [f32; 2],
    pub offset: [f32; 2],
    pub levels: Vec<(u32, u32, u32)>,
    /// Millimetres a pixel of the finest level covers.
    texel: f64,
    response: Option<super::Response>,
}

/// What a pick finds: the element, and which of its faces (as paint names them; empty where it is on none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: Id,
    pub face: &'static str,
}

/// How the card draws a view through a camera: the picture's axes (unit, in the model), where the target is from
/// [`Mesh::origin`], pixels a mm, and how far from the target the picture reaches in depth, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub back: [f32; 3],
    pub target: [f32; 3],
    pub scale: f32,
    pub depth: f32,
    /// In perspective: the lens's focal length in px, how far the eye is from the target, mm, and the card's depth (larger
    /// nearer, 1 at [`NEAR`] in front of the eye and 0 as far past the target as the mesh reaches) as `a + b / ahead` for a
    /// point `ahead` mm in front of the eye.
    pub perspective: Option<Perspective>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Perspective {
    pub focal: f32,
    pub eye: f32,
    pub a: f32,
    pub b: f32,
}

pub struct Tri {
    pub p: [P3; 3],
    /// Its element.
    id: Id,
    /// What is selected here. The original owner still controls patch removal.
    select: Id,
    /// Its place in the scene: of triangles as near, the first there is what a pick finds.
    pub key: u32,
    /// Its face, by its place in the scene's face names.
    pub face: u8,
    /// A flush lining behind a separate surrounding finish.
    lining: bool,
    /// Seen through: the nearest of these in front of what is opaque is what a pixel shows.
    pub clear: bool,
}

impl Tri {
    pub fn hit(&self) -> Hit {
        Hit { id: self.select, face: super::FACE_NAMES.get(usize::from(self.face)).copied().unwrap_or("") }
    }
}

/// A copy of one of [`Mesh::shapes`], as the card places it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// Where its shape's origin is, from [`Mesh::origin`], mm.
    pub at: [f32; 3],
    /// Where its shape's x, y and z axes go, each square to the others: turned, and for a run's tube stretched. A normal
    /// goes along each by its share over the axis's length squared, which keeps it square to a stretched surface.
    pub axes: [[f32; 3]; 3],
    /// One more than the place of its element in [`Mesh::owners`]; and of its element as the part seen through (with how
    /// see-through), 0 where none is.
    pub owner: u32,
    pub clear_owner: u32,
    /// Where its first triangle's plane number is in [`Mesh::instance_planes`].
    pub planes: u32,
}

/// A shape the card holds once: its vertices in [`Mesh::shape_vertices`] (in its object's axes, each vertex's owner and plane
/// 0, as each copy has its own), those that are opaque first and from `clear_from` those seen through, and its copies in
/// [`Mesh::instances`].
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// Two shapes can point at exactly the same vertices. Their copies and pick geometry stay separate.
    pub vertices: std::ops::Range<usize>,
    pub clear_from: usize,
    pub instances: std::ops::Range<usize>,
}

/// Intern the vertices just emitted for a shape. Different inputs can give the same visible geometry.
/// Keep the draw order, plane tables, transparency boundaries and full precision locals of both shapes.
fn share_vertices(vertices: &mut Vec<Vertex>, start: usize, seen: &mut super::QuickMap<(usize, u64), usize>) -> std::ops::Range<usize> {
    use std::collections::hash_map::Entry;
    use std::hash::{Hash, Hasher};

    fn bits(v: &Vertex) -> ([[u32; 3]; 3], [u32; 4]) {
        let Vertex { position, normal, face, color, owner, plane, tex } = *v;
        ([position, normal, face].map(|p| p.map(f32::to_bits)), [color, owner, plane, tex])
    }

    let tail = &vertices[start..];
    let len = tail.len();
    if len == 0 {
        return start..start;
    }
    // Sample just three vertices per shape. Only a mismatch behind the same sample calls for a full
    // hash. Both probes require equality of every bit, and a second collision just leaves this shape alone.
    let mut hash = super::Quick::default();
    for i in [0, len / 2, len - 1] {
        bits(&tail[i]).hash(&mut hash);
    }
    for full in [false, true] {
        if full {
            for v in tail {
                bits(v).hash(&mut hash);
            }
        }
        let at = match seen.entry((len, hash.finish())) {
            Entry::Vacant(slot) => {
                slot.insert(start);
                break;
            }
            Entry::Occupied(slot) => *slot.get(),
        };
        if vertices[at..at + len].iter().map(bits).eq(tail.iter().map(bits)) {
            vertices.truncate(start);
            return at..at + len;
        }
    }
    start..start + len
}

/// A run of [`Mesh::vertices`] (whole triangles), in the order the card draws them, and a box round it, from [`Mesh::origin`],
/// mm. A view leaves out a run that lies wholly outside it, which can't reach a pixel, and draws the rest in the same order, so
/// the picture stays the same to the pixel. Copies are left out each on its own ([`Mesh::visible`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub range: std::ops::Range<usize>,
    pub lo: P3,
    pub hi: P3,
}

/// What of a mesh a view can see: runs of [`Mesh::vertices`] and of [`Mesh::instances`], in order, each apart from the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visible {
    pub vertices: Vec<std::ops::Range<usize>>,
    pub instances: Vec<std::ops::Range<usize>>,
}

/// What a frame draws while the view moves, when all it sees is more than it has time for: the nearest of it, and a box for each
/// group or copy left over, drawn from [`Mesh::cube`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nearest {
    pub seen: Visible,
    pub stand_ins: Vec<Instance>,
}

/// The colour a box standing in for what isn't drawn yet is drawn in.
const STAND_IN: u32 = 200 | 200 << 8 | 200 << 16;

/// At most this many triangles to a group, and at most this part of the mesh's width across.
const GROUP_TRIANGLES: usize = 1024;

const GROUP_WIDE: f64 = 1.0 / 16.0;

/// A patch stays over the mesh under it while it draws, and leaves out there, at most one in this many ([`Mesh::small_patch`]).
const SMALL_PATCH: usize = 32;

/// What a view draws of the triangles drawn of their own is one run across a gap of at most this many left out: what is
/// between draws nothing in view, and fewer draws cost less than it does.
const GAP_TRIANGLES: usize = 2048;

/// Cells across the mesh's box, along each axis, that a view judges first: one wholly in view or wholly out settles all in it.
const CELLS: f64 = 12.0;

/// What lies in one cell of the mesh's box: a sphere round all of it, and the groups and copies whose middles are in it.
#[derive(Default)]
struct Cell {
    middle: P3,
    reach: f64,
    groups: Vec<u32>,
    copies: Vec<u32>,
}

/// A cube from 0 to 1 on each axis, as twelve triangles, two to a face.
fn cube() -> Vec<[P3; 3]> {
    let mut tris = Vec::with_capacity(12);
    for axis in 0..3 {
        for side in [0.0, 1.0] {
            let corner = |a: f64, b: f64| {
                let mut p = [0.0; 3];
                p[axis] = side;
                p[(axis + 1) % 3] = a;
                p[(axis + 2) % 3] = b;
                p
            };
            let (p, q, r, t) = (corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0));
            // Each face turned outward, so its normal points away from the middle.
            if side > 0.5 {
                tris.extend([[p, q, r], [p, r, t]]);
            } else {
                tris.extend([[p, r, q], [p, t, r]]);
            }
        }
    }
    tris
}

/// The middle of a box and how far its corners are from it.
fn sphere((lo, hi): (P3, P3)) -> (P3, f64) {
    let half = mul(sub(hi, lo), 0.5);
    (add(lo, half), dot(half, half).sqrt())
}

/// The groups and copies (spheres from the origin) by the cell of the mesh's box (`radius` round the origin) their middles
/// are in, each cell with a sphere round all it holds.
fn cells(groups: &[(P3, f64)], copies: &[(P3, f64)], radius: f64) -> Vec<Cell> {
    let side = (2.0 * radius / CELLS).max(1.0);
    let key = |p: P3| p.map(|v| ((v + radius) / side).floor().clamp(0.0, CELLS) as i64);
    // Each cell's box so far, its groups and its copies.
    type Bin = (Option<(P3, P3)>, Vec<u32>, Vec<u32>);
    let mut by: BTreeMap<[i64; 3], Bin> = BTreeMap::new();
    let mut add_to = |(middle, reach): (P3, f64), k: u32, copy: bool| {
        let cell = by.entry(key(middle)).or_default();
        let (lo, hi) = (middle.map(|v| v - reach), middle.map(|v| v + reach));
        cell.0 =
            Some(cell.0.map_or((lo, hi), |(l, h)| (std::array::from_fn(|i| l[i].min(lo[i])), std::array::from_fn(|i| h[i].max(hi[i])))));
        if copy { cell.2.push(k) } else { cell.1.push(k) }
    };
    groups.iter().enumerate().for_each(|(k, s)| add_to(*s, k as u32, false));
    copies.iter().enumerate().for_each(|(k, s)| add_to(*s, k as u32, true));
    by.into_values()
        .filter_map(|(b, groups, copies)| {
            let (middle, reach) = sphere(b?);
            Some(Cell { middle, reach, groups, copies })
        })
        .collect()
}

/// Runs of triangles in order, each with its box: a run ends where `starts` says a new one starts, and when it holds `most` or
/// would grow wider than `wide` across any axis.
fn grouped(boxes: impl Iterator<Item = (P3, P3)>, starts: impl Fn(usize) -> bool, most: usize, wide: f64) -> Vec<Group> {
    let size = 3;
    let mut groups: Vec<Group> = Vec::new();
    for (k, (lo, hi)) in boxes.enumerate() {
        let item = k * size..(k + 1) * size;
        if let Some(g) = groups.last_mut().filter(|_| !starts(k)) {
            let (l, h): (P3, P3) = (std::array::from_fn(|i| g.lo[i].min(lo[i])), std::array::from_fn(|i| g.hi[i].max(hi[i])));
            if g.range.len() < most * size && (0..3).all(|i| h[i] - l[i] <= wide) {
                *g = Group { range: g.range.start..item.end, lo: l, hi: h };
                continue;
            }
        }
        groups.push(Group { range: item, lo, hi });
    }
    groups
}

/// A copy, as a pick places it: the triangles it finds are those the scene holds, to the last bit.
pub struct Copy {
    pub place: ComponentInstance,
    /// Its shape's place in [`Mesh::shapes`], and its first triangle's in the scene.
    pub shape: usize,
    pub key: usize,
}

/// A shape, as a pick reads it: its triangles in its object's axes, the face each is on, and a hierarchy over them.
pub struct Local {
    pub tris: Vec<[P3; 3]>,
    pub faces: Vec<&'static str>,
    /// Each triangle's place among a copy's in the scene, and whether it is seen through.
    pub keys: Vec<usize>,
    pub clear: Vec<bool>,
    bvh: OnceLock<Bvh>,
}

impl Local {
    fn boxes(&self) -> Vec<(P3, P3)> {
        self.tris.iter().map(|t| bounds(t.iter()).unwrap_or_default()).collect()
    }

    fn bvh(&self) -> &Bvh {
        self.bvh.get_or_init(|| Bvh::over(&self.boxes(), &|| false).unwrap_or_else(Bvh::empty))
    }
}

/// What every copy of a shape must share to be drawn from one: each triangle's colour, texture and face, and its corners'
/// normals where it is curved, in the shape's axes.
struct Template {
    /// How see-through each is: those seen through all alike.
    alpha: Vec<u8>,
    color: Vec<u32>,
    tex: Vec<u32>,
    face: Vec<&'static str>,
    smooth: Vec<Option<[P3; 3]>>,
}

/// An edge a wireframe draws: its ends in the model, the element it is of (numbered as a vertex's owner is), and the face it
/// picks, as the triangle it is an edge of has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wire {
    pub ends: [P3; 2],
    pub owner: u32,
    face: &'static str,
}

/// A scan's point a card draws: where it is in the model, its colour as a vertex packs one, and its element, numbered as a
/// vertex's owner is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub at: P3,
    pub color: u32,
    pub owner: u32,
}

/// An element a vertex belongs to: the colour its edges are drawn in, and how see-through the view makes it, percent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owner {
    pub id: Id,
    pub select: Id,
    pub edge: Rgb,
    pub transparency: u8,
    /// A separate transparent pane of the same element. Zero for ordinary surfaces.
    pub pane: u32,
    /// The element's pattern frame as the card takes it: where its surface pattern starts (x, y) and its turn's sine and
    /// cosine, so a ground's top is textured on the plan's axes, as the processor draws it ([`crate::view3d::basis`]).
    pub frame: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Node {
    pub(super) lo: P3,
    pub(super) hi: P3,
    /// A leaf's triangles, by place in `order`; or the two nodes it splits into.
    first: usize,
    count: usize,
    children: Option<[usize; 2]>,
}

/// How near a pixel's surface is, as the CPU keeps it (an f32), and the triangle it is.
/// The nearest of what a pixel shows: how near, what it is, and its triangle as placed (none for a scan's point).
type Found = Option<(f32, Hit, Option<[P3; 3]>)>;

/// What the search for [`Found`] holds while it runs: with its place in the scene, so the first of as near ones wins.
type Candidate = Option<(f32, usize, Hit, Option<[P3; 3]>)>;

pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<usize>,
}

/// The cap triangles the card draws, indexed on the cap worker for picking.
pub struct CapPicker {
    caps: Arc<Caps>,
    bvh: Bvh,
}

impl CapPicker {
    /// Index `caps` for ray queries, unless their worker was superseded.
    pub fn new(caps: Arc<Caps>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let boxes: Vec<_> = caps.tris.iter().map(|t| super::bounds(t.p.into_iter()).map(|[lo, hi]| (lo, hi)).unwrap_or_default()).collect();
        Some(Self { caps, bvh: Bvh::over(&boxes, cancelled)? })
    }

    /// The same triangles and patterns used by the renderer.
    pub fn caps(&self) -> &Arc<Caps> {
        &self.caps
    }

    fn nearest(&self, cam: &Camera, at: (f64, f64)) -> Found {
        let project = cam.projector();
        let misses = |b| outside(&project, b, at, 1e-6);
        let mut best: Option<(f32, usize)> = None;
        self.bvh.walk(&|n| (n.lo, n.hi), &misses, &mut |i| {
            let Some(t) = self.caps.tris.get(i) else { return };
            let (parts, count) = project.in_front(&t.p);
            for part in &parts[..count] {
                if let Some(z) = geom::depth_at(weighed(&t.p, part).map(|p| project.at(p)), at) {
                    let z = z as f32;
                    if best.is_none_or(|(d, j)| z > d || z == d && i < j) {
                        best = Some((z, i));
                    }
                }
            }
        });
        let (z, i) = best?;
        let t = self.caps.tris.get(i)?;
        Some((z, Hit { id: t.owner, face: "" }, Some(t.p)))
    }
}

/// A view's shaded surfaces as a card draws them, with the elements' edge colours, the levels it marks and what picks.
pub struct Mesh {
    /// The middle of what is drawn, in the model, mm.
    pub origin: P3,
    /// From [`origin`](Self::origin) to the furthest of it, mm.
    pub radius: f64,
    /// The opaque surfaces' vertices, then from [`clear_from`](Self::clear_from) on those seen through: all but the copies of
    /// [`shapes`](Self::shapes).
    pub vertices: Vec<Vertex>,
    pub clear_from: usize,
    /// The components drawn as one shape placed many times, each opaque: the shapes, their vertices, their copies, and each
    /// copy's triangles' plane numbers (one more than the plane's, as a vertex holds it), which the scene numbers across the
    /// whole model, so the edges between copies, and between a copy and what it touches, are where they are without them.
    pub shapes: Vec<Shape>,
    pub shape_vertices: Vec<Vertex>,
    pub instances: Vec<Instance>,
    /// Plane numbers for instances and stand-ins, then optional texture records for individual corners.
    pub instance_planes: Vec<u32>,
    pub copies: Vec<Copy>,
    pub locals: Vec<Local>,
    /// Each element a vertex belongs to.
    pub owners: Vec<Owner>,
    /// How many owners come before these where a vertex names one: none, but in a patch's mesh ([`Mesh::patched`]) those of the
    /// mesh it lies over, so that a card draws both with one list ([`Mesh::every_owner`]).
    pub owners_from: u32,
    /// The mesh this one is an edit's patch over, drawn and picked without what is gone of it, then this one's own.
    pub under: Option<Under>,
    /// What its planes were numbered by where the view's layer combination parts them, for a patch over it to go on from.
    plane_groups: super::PlaneGroups,
    /// The textures, by the number a vertex holds (the first, 0, is none), and their pixels: each a word of red, green, blue and opacity.
    pub skins: Vec<Skin>,
    pub texels: Vec<u32>,
    // Only triangles with alpha masks need tile coordinates for picking.
    masks: BTreeMap<u32, (super::Sampler, super::mapping::CardMap)>,
    /// The view's edges, silhouettes and ambient shadows, which the card draws as the processor does.
    pub display: super::DisplayOptions,
    /// World-space direction to the sun saved in this view.
    pub sunlight: [f32; 3],
    /// Ambient and direct RGB intensities, shared with the CPU rasterizer.
    pub illumination: [[f32; 3]; 2],
    /// Cast shadow strength and optional contour. A view with the sun off needs no depth pass.
    pub solar: Option<(u8, bool)>,
    /// The triangles drawn of their own, in runs a view can leave out.
    pub groups: Vec<Group>,
    /// Each group's and each copy's middle, from the origin, and how far from it it reaches (a copy's shape as the card places
    /// it), and the cells they lie in.
    /// A cube from 0 to 1 on each axis, in [`shape_vertices`](Self::shape_vertices), opaque, and where its planes are in
    /// [`instance_planes`](Self::instance_planes): what a box standing in for a group or a copy is placed from.
    pub cube: std::ops::Range<usize>,
    pub cube_planes: u32,
    /// Each shape's box, in its axes.
    pub shape_boxes: Vec<(P3, P3)>,
    pub group_spheres: Vec<(P3, f64)>,
    pub copy_spheres: Vec<(P3, f64)>,
    cells: Vec<Cell>,
    /// The section box the view is cut to, least corner and greatest, in the model: what picks, the marks and a card's pixels keep.
    pub section_box: Option<(P3, P3)>,
    /// Hidden line or wireframe: a card paints every surface paper, and only its edges show.
    pub lines: bool,
    /// Wireframe: no surfaces and no level's marks, only [`wires`](Self::wires) on the paper.
    pub wireframe: bool,
    /// The points of the scans the view shows, as many as a picture draws, after the opaque surfaces, in the processor's order.
    pub dots: Vec<Dot>,
    /// Where in [`dots`](Self::dots) those of the scans the view sees through begin, which are drawn with the surfaces seen through.
    pub clear_dots_from: usize,
    /// The owners of the scans seen through: their points, and the nodes of their indexes, are drawn with the surfaces seen through.
    pub clear_owners: Vec<u32>,
    dot_bvh: OnceLock<Bvh>,
    /// The edges a wireframe draws, in the order the processor draws them, which a later one is over an earlier by.
    pub wires: Vec<Wire>,
    levels: Vec<(Id, String, [P3; 4])>,
    level_colors: BTreeMap<Id, Rgb>,
    /// The scope boxes the view shows, and how it draws each's edges.
    boxes: Vec<(Id, Vec<[P3; 2]>)>,
    box_styles: BTreeMap<Id, BoxStyle>,
    pub tris: Vec<Tri>,
    pub bvh: OnceLock<Bvh>,
}

/// The mesh a patch's lies over, as a card holds it already.
#[derive(Clone)]
pub struct Under {
    /// Old and new extents together, in model coordinates, for rebuilding local cast shadows.
    pub changed_bounds: Option<[P3; 2]>,
    pub mesh: Arc<Mesh>,
    /// The elements it isn't drawn or picked for: made again in the patch, or not there any more.
    pub gone: Arc<BTreeSet<Id>>,
}

/// Of a run of a scene's elements: the triangles the view shows, how see-through each of the run's triangles is, and the box round
/// those shown.
type Shown = (Vec<u32>, Vec<u8>, Option<(P3, P3)>);

fn bounds<'a>(points: impl Iterator<Item = &'a P3>) -> Option<(P3, P3)> {
    points.fold(None, |b, p| {
        let (lo, hi) = b.unwrap_or((*p, *p));
        Some((std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))))
    })
}

impl Mesh {
    /// Both parts of the vertex buffer follow the original triangle indices.
    /// Bit 24 of the colour becomes the skip bit of vs_cast on upload.
    fn casters(&self, span: &super::Span) -> impl Iterator<Item = [f32; 3]> + '_ {
        let middle = self.clear_from / 3;
        let range = span.at.clone();
        [0..middle, middle..self.tris.len()].into_iter().flat_map(move |part| {
            let tris = &self.tris[part.clone()];
            let start = part.start + tris.partition_point(|t| (t.key as usize) < range.start);
            let end = part.start + tris.partition_point(|t| (t.key as usize) < range.end);
            self.vertices[3 * start..3 * end].iter().filter(|v| v.color & (1 << 24) == 0).map(|v| v.position)
        })
    }

    /// The mesh of what `look` shows of `scene`, or what a card can't draw of it as the CPU picture does.
    pub fn new(scene: &Scene, look: &Look) -> Result<Mesh, String> {
        Self::new_cancellable(scene, look, &|| false).and_then(|mesh| mesh.ok_or_else(|| "mesh build was cancelled".into()))
    }

    /// The same mesh with no shapes: every copy's triangles its own, as they were before the card placed copies. What the
    /// placed copies are held to.
    pub fn flat(scene: &Scene, look: &Look) -> Result<Mesh, String> {
        Self::build(scene, look, &|| false, false).and_then(|mesh| mesh.ok_or_else(|| "mesh build was cancelled".into()))
    }

    /// The same mesh, abandoning a superseded view between batches of triangles.
    pub fn new_cancellable(scene: &Scene, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Option<Mesh>, String> {
        Self::build(scene, look, cancelled, true)
    }

    /// How many triangles it draws, each copy's counted.
    pub fn triangles(&self) -> usize {
        self.vertices.len() / 3 + self.shapes.iter().map(|s| s.vertices.len() / 3 * s.instances.len()).sum::<usize>()
    }

    fn build(scene: &Scene, look: &Look, cancelled: &(dyn Fn() -> bool + Sync), instancing: bool) -> Result<Option<Mesh>, String> {
        // A big scene's triangles are gone through on the render threads, a run at a time, each run's result put in its place,
        // so what comes out is what one thread makes.
        let pool = (scene.tris.len() >= 65_536).then(super::render_pool).flatten();
        Self::build_on(scene, look, cancelled, instancing, pool)
    }

    /// [`Mesh::build`] on `pool`'s threads, or on this one.
    pub fn build_on(
        scene: &Scene,
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
        instancing: bool,
        pool: Option<&rayon::ThreadPool>,
    ) -> Result<Option<Mesh>, String> {
        Self::build_over(scene, look, cancelled, instancing, (pool, None))
    }

    /// The mesh of `scene`, an edit's patch ([`Scene::patched`]), as `look` shows it, drawn over `below`, the mesh of the scene
    /// that lies under it (or a patch over that mesh, in whose place it goes): `below` stays on the card as it is, so an edit
    /// sends up what it touched. An error where it can't be drawn so (a wireframe, or a scene that is no patch): the mesh is
    /// then made whole; none when `cancelled`. After BIMCraft's `Mesh::patch` (9c046a4c05e8).
    pub fn patched(below: &Arc<Mesh>, scene: &Scene, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Option<Mesh>, String> {
        let base = below.under.as_ref().map_or(below, |u| &u.mesh);
        let Some(under) = &scene.under else { return Err("not an edit's patch".into()) };
        if base.wireframe || look.style() == VisualStyle::Wireframe {
            return Err("a wireframe is made whole".into());
        }
        let pool = (scene.tris.len() >= 65_536).then(super::render_pool).flatten();
        let Some(mut mesh) = Self::build_over(scene, look, cancelled, true, (pool, Some(base)))? else { return Ok(None) };
        let changed_bounds = mesh.solar.and_then(|_| {
            // A colour or texture edit can replace an entire floor without changing
            // any depth. Compare only the replaced runs, in the card's precision.
            // Instances use local coordinates, so include their whole world box.
            let placed = |s: &Scene, span: &super::Span| {
                let from = s.placements.partition_point(|(first, _)| *first < span.at.start);
                s.placements.get(from).is_some_and(|(first, _)| *first < span.at.end)
            };
            let edited = under.gone.iter().map(|&id| (under.scene.span(id), scene.span(id)));
            let added = scene.spans.iter().filter(|s| !under.gone.contains(&s.id)).map(|s| (None, Some(s)));
            let changed = edited.chain(added).filter(|&(old, new)| {
                old.is_some_and(|o| placed(&under.scene, o))
                    || new.is_some_and(|n| placed(scene, n))
                    || !old.into_iter().flat_map(|s| base.casters(s)).eq(new.into_iter().flat_map(|s| mesh.casters(s)))
            });
            let spans = changed.flat_map(|(old, new)| old.into_iter().chain(new)).filter(|s| !s.at.is_empty());
            bounds(spans.flat_map(|s| s.bounds.iter())).map(|(lo, hi)| [lo, hi])
        });
        mesh.under = Some(Under { mesh: Arc::clone(base), gone: Arc::clone(&under.gone), changed_bounds });
        Ok(Some(mesh))
    }

    /// Every element a card draws the mesh with, in the order its vertices number them: those of the mesh a patch lies over, then
    /// its own; each with whether it isn't drawn, as gone from there.
    pub fn every_owner(&self) -> impl Iterator<Item = (&Owner, bool)> + '_ {
        let under = self.under.iter().flat_map(|u| u.mesh.owners.iter().map(|o| (o, u.gone.contains(&o.id))));
        under.chain(self.owners.iter().map(|o| (o, false)))
    }

    /// The owner a vertex, a dot or a wire of this mesh names `number`.
    fn owner_at(&self, number: u32) -> Option<&Owner> {
        self.owners.get(number.checked_sub(1)?.checked_sub(self.owners_from)? as usize)
    }

    /// How many triangles a patch draws over the mesh under it, and how many elements it leaves out there, are few beside what
    /// is there: it may stay as it is for as long as the view does. None for a mesh that is no patch.
    pub fn small_patch(&self) -> Option<bool> {
        let under = self.under.as_ref()?;
        let (own, below) = (self.triangles(), under.mesh.triangles());
        Some(own * SMALL_PATCH <= below && under.gone.len() * SMALL_PATCH <= under.mesh.owners.len())
    }

    /// [`Mesh::build_on`], the scene a patch over the scene `over` is the mesh of where one is given: its points from `over`'s
    /// origin, its owners and planes numbered on from there, and the textures `over` has, used from there.
    fn build_over(
        scene: &Scene,
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
        instancing: bool,
        (pool, over): (Option<&rayon::ThreadPool>, Option<&Mesh>),
    ) -> Result<Option<Mesh>, String> {
        if cancelled() {
            return Ok(None);
        }
        let look = scene.look_in_stories(look);
        let look = look.as_ref();
        let wireframe = look.style() == VisualStyle::Wireframe;
        // Only the shapes the surfaces are drawn from are of use.
        let instancing = instancing && !wireframe;
        // Paper faces with their edges: nothing lit, textured or seen through, as a section's picture.
        let lines = look.style() != VisualStyle::Shaded;
        let plain = look.is_plain();
        // A wireframe draws a scan's points no more than the processor's does.
        let scans: Vec<&super::Scan> = scene.scans.iter().filter(|s| !wireframe && (plain || look.shows(s.owner))).collect();
        // What the view shows, an element's run of triangles at a time.
        // By place in the scene, four bytes each: a big scene's triangles are many.
        let mut shown: Vec<u32> = Vec::new();
        let mut reach: Option<(P3, P3)> = None;
        // How see-through each triangle shown is (`Tri::alpha`), the view asked once an element.
        let mut alphas = vec![0u8; scene.tris.len()];
        let found;
        let spans = if scene.spans.is_empty() {
            found = super::spans_of(scene.tris.iter());
            &found
        } else {
            &scene.spans
        };
        let widen = |reach: Option<(P3, P3)>, (lo, hi): (P3, P3)| {
            Some(match reach {
                None => (lo, hi),
                Some((a, b)) => (std::array::from_fn(|k| a[k].min(lo[k])), std::array::from_fn(|k| b[k].max(hi[k]))),
            })
        };
        // Of a run of elements, those of their triangles the view shows, how see-through each of their triangles is (from the
        // first one's on), and the box round those shown; none when cancelled.
        let of_spans = |run: &[super::Span]| -> Option<Shown> {
            if cancelled() {
                return None;
            }
            let from = run.first().map_or(0, |s| s.at.start);
            let mut out = (Vec::new(), vec![0u8; run.last().map_or(0, |s| s.at.end).saturating_sub(from)], None);
            for span in run {
                if plain || look.shows(span.id) {
                    // A part the view hides (a stair's headroom unless it shows it, a curtain wall's panels or mullions) is left
                    // out of its element's run.
                    let tris = scene.tris.get(span.at.clone()).unwrap_or_default();
                    let part_shown = |t: &super::Tri| if plain { look.forms_show(t.vis, false) } else { t.seen_in(look) };
                    out.0.extend(span.at.clone().zip(tris.iter()).filter(|(_, t)| part_shown(t)).map(|(i, _)| super::plane_number(i)));
                    let at = span.at.start.saturating_sub(from)..span.at.end.saturating_sub(from);
                    for (a, t) in out.1.get_mut(at).unwrap_or_default().iter_mut().zip(tris.iter()) {
                        *a = if lines {
                            0
                        } else if plain {
                            t.clearness()
                        } else {
                            t.clearness().max(look.transparency_of(t.curtain_part(), span.id))
                        };
                    }
                    let [lo, hi] = span.bounds;
                    out.2 = widen(out.2, (lo, hi));
                }
            }
            Some(out)
        };
        let runs: Vec<Option<Shown>> = match pool {
            Some(pool) => pool.install(|| {
                use rayon::prelude::*;
                spans.par_chunks(1024).map(of_spans).collect()
            }),
            None => spans.chunks(1024).map(of_spans).collect(),
        };
        for (run, made) in spans.chunks(1024).zip(runs) {
            let Some((own, clearness, box_)) = made else { return Ok(None) };
            shown.extend(own);
            let from = run.first().map_or(0, |s| s.at.start);
            if let Some(slot) = alphas.get_mut(from..from + clearness.len()) {
                slot.copy_from_slice(&clearness);
            }
            if let Some(b) = box_ {
                reach = widen(reach, b);
            }
        }
        // A wireframe's box comes from the elements as any view's, and it draws none of their surfaces.
        if wireframe {
            shown.clear();
        }
        // What the view sees through is drawn after what it doesn't, each in the order the processor draws it.
        let clear = |i: usize| alphas.get(i).is_some_and(|a| *a > 0);
        // A texture is looked up as the CPU does unless the view colours its surface another way.
        let colour = |t: &super::Tri| {
            if lines {
                crate::render::PAPER
            } else if plain {
                t.color
            } else {
                t.surface(look)
            }
        };
        let textured =
            |t: &super::Tri| !lines && scene.skins.get(t.texture() as usize).is_some_and(Option::is_some) && colour(t) == t.color;
        // Masked faces can have both solid and partially transparent texels.
        // Draw them in both passes unless the whole material already transmits.
        let masks = !lines && scene.skins.iter().flatten().any(super::Sampler::has_alpha);
        let masked = |i: usize| masks && scene.tris.get(i).is_some_and(|t| scene.has_mask(&t) && textured(&t));
        let seen_through: Vec<u32> = shown.iter().copied().filter(|&i| clear(i as usize) || masked(i as usize)).collect();
        shown.retain(|&i| !clear(i as usize));
        let solid = shown.len();
        shown.extend(seen_through);
        let shown = shown;
        let mapped = !lines && !scene.mappings.is_empty();
        let packed = |t: &super::Tri| {
            let Rgb(r, g, b) = colour(t);
            // The high byte travels in the unused normal components on upload.
            // Include the policy in the instance key, even for textured faces.
            let policy = if look.sun.enabled() {
                let shadow = crate::object::visibility::Shadow::from_packed(t.vis);
                let casts = t.clearness() == 0 && !scene.has_mask(t) && shadow.casts(t.alpha(look) > 0) && !look.wire(t.owner);
                u32::from(!casts) << 24 | u32::from(!shadow.receive) << 25
            } else {
                0
            };
            u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16 | policy
        };
        let tex_of = |t: &super::Tri| {
            if textured(t) || (!lines && !scene.responses.is_empty() && scene.response(t, colour(t)).is_some()) { t.texture() } else { 0 }
        };
        // The copies drawn from their shape: shown, opaque, and in every triangle coloured, textured, faced and curved as the
        // first such copy of the shape is.
        let mut templates: Vec<Option<Template>> = (0..scene.shapes.len()).map(|_| None).collect();
        let mut taken = vec![false; if instancing && !scene.placements.is_empty() { scene.tris.len() } else { 0 }];
        let alpha_at = |i: usize| alphas.get(i).copied().unwrap_or(0).min(100);
        let face_at = |i: usize| scene.faces.get(i).unwrap_or("");
        let smooth_at = |i: usize| scene.smooth.get(i).and_then(Option::as_deref).map(|c| c.map(unit));
        // The copies that may be drawn from their shape, in the scene's order, and whether each is its shape's first, which
        // the others are held to.
        let mut candidates: Vec<(usize, ComponentInstance, bool)> = Vec::new();
        // Whether a copy may be drawn from its shape at all: shown, and see-through one way.
        let may = |&(first, place): &(usize, ComponentInstance)| {
            let Some(local) = scene.shapes.get(place.shape) else { return false };
            if first + local.len() > scene.tris.len() {
                return false;
            }
            if !(plain || (look.shows(place.owner) && scene.tris.get(first).is_none_or(|t| t.seen_in(look)))) {
                return false;
            }
            // A projected texture can depend on the placement, even on an otherwise identical
            // shape. Give these copies their own vertices. Other shapes still use instancing.
            if masks && (first..first + local.len()).any(masked) {
                return false;
            }
            if mapped
                && scene.mappings.overlaps(first, first + local.len())
                && (first..first + local.len()).any(|i| scene.mappings.contains(i) && scene.tris.get(i).is_some_and(|t| textured(&t)))
            {
                return false;
            }
            // One owner for what is seen through of a copy, so one way see-through.
            let mut clear_alphas = (first..first + local.len()).map(alpha_at).filter(|a| *a > 0);
            !clear_alphas.next().is_some_and(|a| clear_alphas.any(|b| b != a))
        };
        let placements: &[(usize, ComponentInstance)] = if instancing { &scene.placements } else { &[] };
        let mays: Vec<bool> = match pool {
            Some(pool) => pool.install(|| {
                use rayon::prelude::*;
                placements.par_iter().map(may).collect()
            }),
            None => placements.iter().map(may).collect(),
        };
        if cancelled() {
            return Ok(None);
        }
        for (&(first, place), may) in placements.iter().zip(mays) {
            if !may {
                continue;
            }
            let Some(local) = scene.shapes.get(place.shape) else { continue };
            let leads = match templates.get_mut(place.shape) {
                Some(slot @ None) => {
                    let Some(tris) = scene.tris.get(first..first + local.len()) else { continue };
                    *slot = Some(Template {
                        alpha: (first..first + tris.len()).map(alpha_at).collect(),
                        color: tris.iter().map(packed).collect(),
                        tex: tris.iter().map(tex_of).collect(),
                        face: (first..first + tris.len()).map(face_at).collect(),
                        smooth: (first..first + tris.len()).map(|i| smooth_at(i).map(|c| c.map(|n| place.local_normal(n)))).collect(),
                    });
                    true
                }
                Some(Some(_)) => false,
                None => continue,
            };
            candidates.push((first, place, leads));
        }
        // Each other copy against its shape's first: the same in every triangle's colour, texture, face, see-through and curve.
        let fits = |&(first, place, leads): &(usize, ComponentInstance, bool)| {
            leads
                || templates.get(place.shape).and_then(Option::as_ref).is_some_and(|template| {
                    let len = template.alpha.len();
                    let rest = |k: usize| {
                        let near = |a: P3, b: P3| (0..3).all(|i| (a[i] - b[i]).abs() <= 1e-6);
                        let curved = match (template.smooth.get(k).copied().flatten(), smooth_at(first + k)) {
                            (None, None) => true,
                            (Some(own), Some(seen)) => (0..3).all(|c| near(place.normal(own[c]), seen[c])),
                            _ => false,
                        };
                        template.alpha.get(k) == Some(&alpha_at(first + k)) && template.face.get(k) == Some(&face_at(first + k)) && curved
                    };
                    let same = |k: usize, t: &super::Tri| {
                        template.color.get(k) == Some(&packed(t)) && template.tex.get(k) == Some(&tex_of(t)) && rest(k)
                    };
                    // A copy held once is told by what its triangles are, never placing their points, which aren't asked.
                    if let Some(mut tris) = scene.tris.unplaced(first, len) {
                        return tris.by_ref().enumerate().all(|(k, t)| same(k, &t));
                    }
                    scene.tris.get(first..first + len).is_some_and(|tris| tris.iter().enumerate().all(|(k, t)| same(k, t)))
                })
        };
        let fitting: Vec<bool> = match (candidates.len() >= 1000).then(super::render_pool).flatten() {
            Some(pool) => {
                use rayon::prelude::*;
                pool.install(|| candidates.par_iter().map(fits).collect())
            }
            None => candidates.iter().map(fits).collect(),
        };
        if cancelled() {
            return Ok(None);
        }
        let mut chosen: Vec<(usize, ComponentInstance)> = Vec::new();
        for (&(first, place, _), fit) in candidates.iter().zip(fitting) {
            let len = scene.shapes.get(place.shape).map_or(0, Vec::len);
            if fit {
                taken.get_mut(first..first + len).into_iter().flatten().for_each(|t| *t = true);
                chosen.push((first, place));
            }
        }
        let is_taken = |i: usize| taken.get(i).copied().unwrap_or(false);
        let clear_from = shown[..solid].iter().filter(|&&i| !is_taken(i as usize)).count() * 3;
        let drawn = shown.iter().filter(|&&i| !is_taken(i as usize)).count();
        let levels: Vec<_> = scene.levels.iter().filter(|(id, ..)| !wireframe && (plain || look.shows(*id))).cloned().collect();
        let boxes: Vec<_> = scene.boxes.iter().filter(|(id, _)| !wireframe && (plain || look.shows(*id))).cloned().collect();
        // The box round what is shown (the box round its elements' boxes) and the levels.
        let corners = levels.iter().flat_map(|(.., c)| c.iter());
        let reached = reach.iter().flat_map(|(lo, hi)| [lo, hi]);
        let scanned = scans.iter().flat_map(|s| s.corners.iter());
        let (lo, hi) = bounds(reached.chain(corners).chain(scanned)).unwrap_or(([0.0; 3], [0.0; 3]));
        let (origin, radius) = match over {
            None => (mul(add(lo, hi), 0.5), dot(sub(hi, lo), sub(hi, lo)).sqrt() * 0.5),
            // From the origin of what it lies over, as far as either reaches.
            Some(base) if reach.is_none() && levels.is_empty() => (base.origin, base.radius),
            Some(base) => {
                let far: P3 = std::array::from_fn(|k| (lo[k] - base.origin[k]).abs().max((hi[k] - base.origin[k]).abs()));
                (base.origin, base.radius.max(dot(far, far).sqrt()))
            }
        };
        let owners_from = over.map_or(0, |m| m.owners.len() as u32);
        let (display_planes, plane_groups) = scene.display_planes_over(look, over.map(|m| &m.plane_groups));
        let mut mesh = Mesh {
            origin,
            radius,
            vertices: Vec::new(),
            clear_from,
            shapes: Vec::new(),
            shape_vertices: Vec::new(),
            instances: Vec::new(),
            instance_planes: Vec::new(),
            copies: Vec::new(),
            locals: Vec::new(),
            owners: Vec::new(),
            owners_from,
            under: None,
            plane_groups,
            skins: vec![Skin::default(); scene.skins.len()],
            texels: Vec::new(),
            masks: BTreeMap::new(),
            display: look.display(),
            sunlight: look.sun.direction().map(|v| v as f32),
            illumination: {
                let light = super::Lighting::new(look);
                [light.ambient, light.direct].map(|rgb| rgb.map(|v| v as f32))
            },
            solar: (look.sun.enabled() && !wireframe).then_some((look.sun.strength, look.sun.contours)),
            groups: Vec::new(),
            cube: 0..0,
            cube_planes: 0,
            shape_boxes: Vec::new(),
            group_spheres: Vec::new(),
            copy_spheres: Vec::new(),
            cells: Vec::new(),
            section_box: look.section_box(),
            lines,
            wireframe,
            wires: Vec::new(),
            dots: Vec::new(),
            clear_dots_from: 0,
            clear_owners: Vec::new(),
            dot_bvh: OnceLock::new(),
            level_colors: levels.iter().map(|(id, ..)| (*id, look.edge(*id, DATUM))).collect(),
            levels,
            box_styles: boxes.iter().map(|(id, _)| (*id, box_style(look, *id))).collect(),
            boxes,
            tris: Vec::new(),
            bvh: OnceLock::new(),
        };
        // However many there are: a model too big for this machine's memory is said, not an abort.
        let room = |_| "more than this machine's memory holds".to_string();
        let mut vertices: Vec<[Vertex; 3]> = Vec::new();
        vertices.try_reserve_exact(drawn).map_err(room)?;
        mesh.tris.try_reserve_exact(drawn).map_err(room)?;
        // An element's parts may have edges of their own colours (a curtain wall's): one owner for each.
        type OwnerKey = (Id, Id, u8, u32, (u8, u8, u8));
        let mut owners: BTreeMap<OwnerKey, u32> = BTreeMap::new();
        // The last asked: the triangles of an element come together.
        let mut last: Option<(OwnerKey, u32)> = None;
        let frames = &scene.frames;
        let mut owner_of = |mesh: &mut Mesh, id: Id, select: Id, alpha: u8, pane: u32, edge: Rgb| {
            let key = (id, select, alpha, pane, (edge.0, edge.1, edge.2));
            if let Some((was, n)) = last
                && was == key
            {
                return n;
            }
            let n = *owners.entry(key).or_insert_with(|| {
                let [ox, oy, turn] = frames.get(&id).copied().unwrap_or([0.0, 0.0, 0.0]);
                let (sin, cos) = turn.to_radians().sin_cos();
                mesh.owners.push(Owner {
                    id,
                    select,
                    edge,
                    pane,
                    transparency: alpha,
                    frame: [ox as f32, oy as f32, sin as f32, cos as f32],
                });
                owners_from + mesh.owners.len() as u32
            });
            last = Some((key, n));
            n
        };
        // Each triangle's owner, as `owner_of` is asked: what it is asked is worked out on the render threads.
        let edge_of = |&i: &u32| {
            scene
                .tris
                .get(i as usize)
                .map(|t| (t.owner, super::surface_owner(&t, look), alpha_at(i as usize), t.pane(), t.edge(look, EDGE)))
        };
        // The owners numbered in the order they are met, a copy's among them; and what is drawn of its own, with its owner.
        let mut own: Vec<(u32, u32)> = Vec::new();
        own.try_reserve_exact(drawn).map_err(room)?;
        // A run at a time, so what is asked of a big scene's triangles is never held for all of them at once.
        for run in shown.chunks(1 << 20) {
            let asked: Vec<_> = match pool {
                Some(pool) => pool.install(|| {
                    use rayon::prelude::*;
                    run.par_iter().map(edge_of).collect()
                }),
                None => run.iter().map(edge_of).collect(),
            };
            if cancelled() {
                return Ok(None);
            }
            for (&i, ask) in run.iter().zip(asked) {
                let Some((id, select, alpha, pane, edge)) = ask else { continue };
                let owner = owner_of(&mut mesh, id, select, alpha, pane, edge);
                if !is_taken(i as usize) {
                    own.push((i, owner));
                }
            }
        }
        let vertices_of = |&(i, owner): &(u32, u32)| {
            let i = i as usize;
            let t = &scene.tris.get(i).unwrap_or_default();
            // A joined wall's end can be flush with a named finish or
            // meet the back of a reveal right along a triangulation edge.
            let finish = matches!(scene.faces.get(i), Some("interior" | "exterior")) || t.face == Some(super::REVEAL_FACE);
            let color = packed(t) | (u32::from(finish) << 26) | (u32::from(t.face == Some(super::lining::FACE)) << 27);
            let face = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            let smooth = scene.smooth.get(i).and_then(Option::as_deref);
            let plane = display_planes.get(i).map_or(super::plane_number(i), |p| *p).saturating_add(1);
            let tex = tex_of(t);
            std::array::from_fn(|k| {
                let normal = smooth.map_or(face, |n| unit(n[k])).map(|v| v as f32);
                let position = sub(t.p[k], origin).map(|v| v as f32);
                Vertex { position, normal, face: face.map(|v| v as f32), color, owner, plane, tex }
            })
        };
        let pick_of = |&(i, _): &(u32, u32)| {
            let i = i as usize;
            let t = &scene.tris.get(i).unwrap_or_default();
            let face = scene.faces.code(i);
            let lining = t.face == Some(super::lining::FACE);
            Tri { p: t.p, id: t.owner, select: super::surface_owner(t, look), key: super::plane_number(i), face, lining, clear: clear(i) }
        };
        match pool {
            Some(pool) => pool.install(|| {
                use rayon::prelude::*;
                vertices.par_extend(own.par_iter().map(vertices_of));
                mesh.tris.par_extend(own.par_iter().map(pick_of));
            }),
            None => {
                vertices.extend(own.iter().map(vertices_of));
                mesh.tris.extend(own.iter().map(pick_of));
            }
        }
        drop(own);
        mesh.vertices = vertices.into_flattened();
        if cancelled() {
            return Ok(None);
        }
        // Each shape once, in its object's axes, and its copies, in the order of the scene.
        let too_many = || "more copies' triangles than the card counts".to_string();
        let mut by_shape: Vec<Vec<&(usize, ComponentInstance)>> = vec![Vec::new(); templates.len()];
        for copy in &chosen {
            if let Some(copies) = by_shape.get_mut(copy.1.shape) {
                copies.push(copy);
            }
        }
        let mut ranges = super::QuickMap::default();
        for (shape, (template, copies)) in templates.into_iter().zip(by_shape).enumerate() {
            if cancelled() {
                return Ok(None);
            }
            let (Some(template), Some(local)) = (template, scene.shapes.get(shape)) else { continue };
            if copies.is_empty() {
                continue;
            }
            let start = mesh.shape_vertices.len();
            // What is opaque, then what is seen through, each in the scene's order.
            let seen_through = |k: &usize| template.alpha.get(*k).is_some_and(|a| *a > 0);
            let order: Vec<usize> = (0..local.len()).filter(|k| !seen_through(k)).chain((0..local.len()).filter(seen_through)).collect();
            let clear_alpha = template.alpha.iter().copied().find(|a| *a > 0);
            let mut clear_from = None;
            for &k in &order {
                let Some(t) = local.get(k) else { continue };
                if seen_through(&k) && clear_from.is_none() {
                    clear_from = Some(mesh.shape_vertices.len() - start);
                }
                let face = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
                let smooth = template.smooth.get(k).copied().flatten();
                for (c, p) in t.iter().enumerate() {
                    let normal = smooth.map_or(face, |n| n[c]).map(|v| v as f32);
                    mesh.shape_vertices.push(Vertex {
                        position: p.map(|v| v as f32),
                        normal,
                        face: face.map(|v| v as f32),
                        color: template.color.get(k).copied().unwrap_or(0),
                        owner: 0,
                        plane: 0,
                        tex: template.tex.get(k).copied().unwrap_or(0),
                    });
                }
            }
            let index = mesh.shapes.len();
            let first_instance = mesh.instances.len();
            for &&(first, place) in &copies {
                let edge = scene.tris.get(first).map_or(EDGE, |t| t.edge(look, EDGE));
                let owner = owner_of(&mut mesh, place.owner, place.owner, 0, 0, edge);
                let clear_owner = clear_alpha.map_or(0, |a| owner_of(&mut mesh, place.owner, place.owner, a, 0, edge));
                let planes = u32::try_from(mesh.instance_planes.len()).map_err(|_| too_many())?;
                mesh.instance_planes.try_reserve(local.len()).map_err(room)?;
                for i in order.iter().map(|k| first + k) {
                    mesh.instance_planes.push(display_planes.get(i).map_or(super::plane_number(i), |p| *p).saturating_add(1));
                }
                let at = sub(place.at, origin).map(|v| v as f32);
                let axes = place.axes.map(|v| v.map(|x| x as f32));
                mesh.instances.push(Instance { at, axes, owner, clear_owner, planes });
                mesh.copies.push(Copy { place, shape: index, key: first });
            }
            let vertices = share_vertices(&mut mesh.shape_vertices, start, &mut ranges);
            let clear_from = vertices.start + clear_from.unwrap_or(vertices.len());
            mesh.shapes.push(Shape { vertices, clear_from, instances: first_instance..mesh.instances.len() });
            mesh.locals.push(Local {
                tris: order.iter().filter_map(|k| local.get(*k).copied()).collect(),
                faces: order.iter().map(|k| template.face.get(*k).copied().unwrap_or("")).collect(),
                clear: order.iter().map(seen_through).collect(),
                keys: order,
                bvh: OnceLock::new(),
            });
        }
        drop(ranges);
        if wireframe {
            let Some(edges) = scene.edges_cancellable(cancelled) else { return Ok(None) };
            mesh.wires.try_reserve_exact(edges.len()).map_err(room)?;
            for (k, &(i, ends)) in edges.iter().enumerate() {
                if k % 8192 == 0 && cancelled() {
                    return Ok(None);
                }
                let Some(t) = scene.tris.get(i).filter(|t| t.seen_in(look) && look.forms_show(t.vis, false)) else { continue };
                let owner = owner_of(&mut mesh, t.owner, t.owner, 0, 0, t.edge(look, EDGE));
                mesh.wires.push(Wire { ends, owner, face: face_at(i) });
            }
        }
        // The points, every so many as the processor's picture takes them.
        let step = super::every(scans.iter().map(|s| s.points.len()).sum());
        mesh.dots.try_reserve_exact(scans.iter().map(|s| s.points.len().div_ceil(step)).sum()).map_err(room)?;
        // Those seen through after the rest (not in hidden line, where nothing is), their owners saying how much.
        let alpha_of = |s: &super::Scan| if lines { 0 } else { s.alpha(plain, look) };
        let ordered: Vec<&super::Scan> =
            scans.iter().filter(|s| alpha_of(s) == 0).chain(scans.iter().filter(|s| alpha_of(s) > 0)).copied().collect();
        let mut clear_dots_from = None;
        for scan in ordered {
            if cancelled() {
                return Ok(None);
            }
            let alpha = alpha_of(scan);
            if alpha > 0 && clear_dots_from.is_none() {
                clear_dots_from = Some(mesh.dots.len());
            }
            let owner = owner_of(&mut mesh, scan.owner, scan.owner, alpha, 0, look.edge(scan.owner, EDGE));
            if alpha > 0 && !mesh.clear_owners.contains(&owner) {
                mesh.clear_owners.push(owner);
            }
            let paint = scan.paint(plain, look);
            for (i, p) in scan.points.iter().enumerate().step_by(step) {
                if i % 8192 == 0 && cancelled() {
                    return Ok(None);
                }
                let at = scan.place(*p);
                let Rgb(r, g, b) = paint.colour(i, at);
                let color = u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16;
                mesh.dots.push(Dot { at, color, owner });
            }
        }
        mesh.clear_dots_from = clear_dots_from.unwrap_or(mesh.dots.len());
        // The cube a box standing in is placed from, its faces' planes numbered past the scene's.
        let start = mesh.shape_vertices.len();
        let base = u32::try_from(scene.tris.len().max(scene.table.next)).map_err(|_| too_many())?.saturating_add(1);
        mesh.cube_planes = u32::try_from(mesh.instance_planes.len()).map_err(|_| too_many())?;
        for (k, t) in cube().iter().enumerate() {
            let face = unit(cross(sub(t[1], t[0]), sub(t[2], t[0]))).map(|v| v as f32);
            for p in t {
                let position = p.map(|v| v as f32);
                mesh.shape_vertices.push(Vertex { position, normal: face, face, color: STAND_IN, owner: 0, plane: 0, tex: 0 });
            }
            mesh.instance_planes.push(base.saturating_add(k as u32 / 2));
        }
        mesh.cube = start..mesh.shape_vertices.len();
        // The textures used, in order.
        let mark = |mut used: Vec<bool>, v: &Vertex| {
            if let Some(u) = used.get_mut(v.tex as usize) {
                *u = true;
            }
            used
        };
        let either = |a: Vec<bool>, b: Vec<bool>| a.iter().zip(&b).map(|(x, y)| *x || *y).collect::<Vec<bool>>();
        let none = || vec![false; scene.skins.len()];
        let used: Vec<bool> = match pool {
            Some(pool) => pool.install(|| {
                use rayon::prelude::*;
                mesh.vertices.par_iter().chain(mesh.shape_vertices.par_iter()).fold(none, mark).reduce(none, either)
            }),
            None => mesh.vertices.iter().chain(&mesh.shape_vertices).fold(none(), mark),
        };
        let used: Vec<u32> = used.iter().enumerate().filter(|(t, u)| **u && *t > 0).map(|(t, _)| t as u32).collect();
        // A patch looks its textures up in the mesh it lies over, where that has every one.
        let there = over.is_some_and(|m| {
            used.iter().all(|t| {
                !scene.under.as_ref().is_some_and(|u| u.finishes.contains(t))
                    && m.skins.get(*t as usize).is_some_and(|s| !s.levels.is_empty() || s.response.is_some())
            })
        });
        if there {
            mesh.skins.clear();
        }
        for id in if there { Vec::new() } else { used } {
            if cancelled() {
                return Ok(None);
            }
            let response = scene.responses.get(id as usize).copied().flatten();
            let Some(Some(sampler)) = scene.skins.get(id as usize) else {
                mesh.skins[id as usize].response = response;
                continue;
            };
            let plan = sampler.plan();
            let mut levels = Vec::new();
            for (level, (w, h, rgb)) in plan.levels.iter().enumerate() {
                levels.push((mesh.texels.len() as u32, *w as u32, *h as u32));
                let opacity = sampler.opacity(level);
                mesh.texels.extend(
                    rgb.as_chunks::<3>()
                        .0
                        .iter()
                        .enumerate()
                        .map(|(i, &[r, g, b])| u32::from_le_bytes([r, g, b, opacity.map_or(255, |a| a[i])])),
                );
            }
            let f = |v: f64| v as f32;
            mesh.skins[id as usize] = Skin {
                size: plan.size.map(f),
                turn: [f(plan.turn.0), f(plan.turn.1)],
                offset: plan.offset.map(f),
                levels,
                texel: plan.texel,
                response,
            };
        }
        // All material slots and plane offsets are now fixed. Keep the 40-byte corner layout:
        // only a mapped, visible triangle needs any extra words. A corner's slot is part of
        // its packed vertex key, so two sides of a UV seam cannot be indexed as one corner.
        if mesh.skins.len() > CYLINDER as usize {
            return Err("more materials than the card can address".into());
        }
        if mapped || masks {
            use super::mapping::CardMap;
            for (i, (tri, vertices)) in mesh.tris.iter().zip(mesh.vertices.as_chunks_mut::<3>().0).enumerate() {
                if i % 8192 == 0 && cancelled() {
                    return Ok(None);
                }
                let id = vertices[0].tex;
                if id == 0 {
                    continue;
                }
                let Some(Some(sampler)) = scene.skins.get(id as usize) else { continue };
                let mut uv = scene.mappings.card_uv(tri.key as usize, tri.p, sampler)?;
                if sampler.has_alpha() {
                    // Masked triangles use the same coordinates for shading and the hit test.
                    if uv.is_none() {
                        let t = scene.tris.get(tri.key as usize).ok_or("missing masked face")?;
                        let [ox, oy, turn] = frames.get(&t.owner).copied().unwrap_or_default();
                        let [across, up, n] = super::basis(&t, turn);
                        let coords = t.p.map(|at| {
                            let p = if n[2] > super::PAVED { [at[0] - ox, at[1] - oy, at[2]] } else { at };
                            [dot(p, across), dot(p, up)]
                        });
                        uv = Some(CardMap::Tile(
                            sampler.triangle_uv(coords, false).ok_or("masked texture exceeds graphics card precision")?,
                        ));
                    }
                    if let Some(points) = uv {
                        mesh.masks.insert(tri.key, (sampler.clone(), points));
                    }
                }
                let Some(uv) = uv else { continue };
                let words = if matches!(uv, CardMap::Tile(_)) { 9 } else { 12 };
                if mesh.instance_planes.len() > MAPPED as usize - words {
                    return Err("more mapped corners than the card can address".into());
                }
                mesh.instance_planes.try_reserve(words).map_err(room)?;
                for (k, vertex) in vertices.iter_mut().enumerate() {
                    vertex.tex = MAPPED | mesh.instance_planes.len() as u32;
                    match uv {
                        CardMap::Tile(points) => {
                            mesh.instance_planes.push(id);
                            mesh.instance_planes.extend(points[k].map(f32::to_bits));
                        }
                        CardMap::Round { local, sphere } => {
                            mesh.instance_planes.push(id | if sphere { SPHERE } else { CYLINDER });
                            mesh.instance_planes.extend(local[k].map(f32::to_bits));
                        }
                    }
                }
            }
        }
        if cancelled() {
            return Ok(None);
        }
        let f = |p: [f32; 3]| p.map(f64::from);
        let wide = radius * 2.0 * GROUP_WIDE;
        // Feed the ordered run builder directly. Keeping every triangle's pair of
        // f64 corners until grouping is finished costs 48 MB per million triangles.
        let triangles = mesh.vertices.as_chunks::<3>().0.iter().map(|[a, b, c]| {
            let [a, b, c] = [f(a.position), f(b.position), f(c.position)];
            (std::array::from_fn(|k| a[k].min(b[k]).min(c[k])), std::array::from_fn(|k| a[k].max(b[k]).max(c[k])))
        });
        mesh.groups = grouped(triangles, |k| k * 3 == mesh.clear_from, GROUP_TRIANGLES, wide);
        if cancelled() {
            return Ok(None);
        }
        // A copy's reach: its shape's box as the card places it.
        mesh.shape_boxes = mesh
            .shapes
            .iter()
            .map(|sh| {
                super::bounds(mesh.shape_vertices.get(sh.vertices.clone()).unwrap_or_default().iter().map(|v| f(v.position)))
                    .map(|[lo, hi]| (lo, hi))
                    .unwrap_or_default()
            })
            .collect();
        let boxes = mesh
            .shapes
            .iter()
            .zip(&mesh.shape_boxes)
            .flat_map(|(shape, &(lo, hi))| std::iter::repeat_n((mul(add(lo, hi), 0.5), mul(sub(hi, lo), 0.5)), shape.instances.len()));
        mesh.copy_spheres = mesh
            .instances
            .iter()
            .zip(boxes)
            .map(|(c, (middle, half))| {
                let axes = c.axes.map(f);
                let at: P3 = std::array::from_fn(|i| f64::from(c.at[i]) + (0..3).map(|a| middle[a] * axes[a][i]).sum::<f64>());
                let reach: P3 = std::array::from_fn(|i| (0..3).map(|a| half[a] * axes[a][i].abs()).sum::<f64>());
                (at, dot(reach, reach).sqrt())
            })
            .collect();
        mesh.group_spheres = mesh.groups.iter().map(|g| sphere((g.lo, g.hi))).collect();
        mesh.cells = cells(&mesh.group_spheres, &mesh.copy_spheres, radius);
        if cancelled() { Ok(None) } else { Ok(Some(mesh)) }
    }

    /// Parallel views use one mip across the picture. For perspective pass the
    /// finest level, texel size and last level so the fragment can choose by depth.
    pub fn lookups(&self, cam: &Camera) -> Vec<[u32; 12]> {
        let foot = 1.0 / cam.scale.max(1e-9);
        self.skins
            .iter()
            .map(|s| {
                let level = if cam.lens.is_some() { 0 } else { crate::texture::level_for(s.texel, foot, s.levels.len()) };
                let last = if cam.lens.is_some() { s.levels.len().saturating_sub(1) as u32 } else { 0 };
                // Flat materials use the vacant tile offset for their RGB.
                let base = s.response.map_or(0, |r| u32::from_le_bytes([r.color[0], r.color[1], r.color[2], 0]));
                let (start, w, h) = s.levels.get(level).copied().unwrap_or((base, 0, 0));
                let gain = s.response.map_or([100, 100], |r| [r.ambient, r.diffuse]);
                let f = |v: f32| v.to_bits();
                [
                    f(s.size[0]),
                    f(s.size[1]),
                    f(s.turn[0]),
                    f(s.turn[1]),
                    f(s.offset[0]),
                    f(s.offset[1]),
                    f(s.texel as f32),
                    u32::from_le_bytes([gain[0], gain[1], 0, 0]),
                    start,
                    w,
                    h,
                    last,
                ]
            })
            .collect()
    }

    /// How a card draws the mesh through `cam`.
    pub fn view(&self, cam: &Camera) -> View {
        let (back, right, up) = cam.axes();
        let target = sub(cam.target, self.origin);
        let f = |v: P3| v.map(|x| x as f32);
        let depth = self.radius + dot(target, target).sqrt() + 1.0;
        let perspective = cam.focal().zip(cam.eye_distance()).map(|(focal, eye)| {
            let far = (eye + depth).max(2.0 * NEAR);
            let b = NEAR * far / (far - NEAR);
            Perspective { focal: focal as f32, eye: eye as f32, a: (-NEAR / (far - NEAR)) as f32, b: b as f32 }
        });
        View { right: f(right), up: f(up), back: f(back), target: f(target), scale: cam.scale as f32, depth: depth as f32, perspective }
    }

    /// What a card draws of the mesh through `cam`: every group and copy but those wholly past one side of what the picture
    /// reaches, which leave no pixel, each tested as a sphere round it, padded for the card's f32 arithmetic.
    pub fn visible(&self, cam: &Camera) -> Visible {
        self.visible_cut(cam, self.section_box)
    }

    /// [`visible`](Self::visible), cut to section box `cut` (a box being dragged, or the mesh's own): what lies wholly past one
    /// of its sides leaves no pixel either.
    pub fn visible_cut(&self, cam: &Camera, cut: Option<(P3, P3)>) -> Visible {
        let view = self.view(cam);
        let f = |v: [f32; 3]| v.map(f64::from);
        let (right, up, back, target) = (f(view.right), f(view.up), f(view.back), f(view.target));
        let across = view.perspective.map_or(f64::from(view.scale), |p| f64::from(p.focal));
        let (sx, sy) = (2.0 * across / f64::from(cam.width.max(1)), 2.0 * across / f64::from(cam.height.max(1)));
        let pad = 1e-4 * (self.radius + dot(target, target).sqrt()) + 1.0;
        // Each side of the clip volume as a plane: a point `d` from the aim is past it where d·n > k.
        let (r, u) = (mul(right, sx), mul(up, sy));
        let planes: Vec<(P3, f64)> = match view.perspective {
            // Across, past the eye's sight: x > w, with w how far ahead of the eye; in depth, nearer than the near plane
            // (a·ahead + b > ahead) or beyond the far one (a·ahead + b < 0).
            Some(lens) => {
                let (eye, a, b) = (f64::from(lens.eye), f64::from(lens.a), f64::from(lens.b));
                let mut planes =
                    vec![(add(r, back), eye), (add(mul(r, -1.0), back), eye), (add(u, back), eye), (add(mul(u, -1.0), back), eye)];
                planes.push((back, eye - b / (1.0 - a)));
                if a < 0.0 {
                    planes.push((mul(back, -1.0), -b / a - eye));
                }
                planes
            }
            None => {
                let depth = f64::from(view.depth);
                vec![(r, 1.0), (mul(r, -1.0), 1.0), (u, 1.0), (mul(u, -1.0), 1.0), (back, depth), (mul(back, -1.0), depth)]
            }
        };
        let mut planes = planes;
        if let Some((lo, hi)) = cut {
            for i in 0..3 {
                let axis: P3 = std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 });
                let at = self.origin[i] + target[i];
                planes.push((axis, hi[i] - at));
                planes.push((mul(axis, -1.0), at - lo[i]));
            }
        }
        let planes: Vec<(P3, f64, f64)> = planes.into_iter().map(|(n, k)| (n, k, dot(n, n).sqrt())).collect();
        // Out, in, or neither: past one side, or within every side.
        let judge = |(middle, reach): (P3, f64)| {
            let d = sub(middle, target);
            let mut within = true;
            for (n, k, len) in &planes {
                let (along, room) = (dot(d, *n) - k, (reach + pad) * len);
                if along > room + 1e-6 * (along.abs() + k.abs()) {
                    return Some(false);
                }
                within &= along < -room;
            }
            within.then_some(true)
        };
        // All of it within every side: all of it is drawn, as an orbit round the whole model draws it, without looking further.
        if judge(([0.0; 3], self.radius)) == Some(true) {
            return Visible {
                vertices: (!self.vertices.is_empty()).then_some(0..self.vertices.len()).into_iter().collect(),
                instances: (!self.instances.is_empty()).then_some(0..self.instances.len()).into_iter().collect(),
            };
        }
        let (mut own, mut copies) = (vec![false; self.groups.len()], vec![false; self.instances.len()]);
        for cell in &self.cells {
            match judge((cell.middle, cell.reach)) {
                Some(false) => {}
                Some(true) => {
                    cell.groups.iter().for_each(|&g| own.get_mut(g as usize).into_iter().for_each(|s| *s = true));
                    cell.copies.iter().for_each(|&c| copies.get_mut(c as usize).into_iter().for_each(|s| *s = true));
                }
                None => {
                    for (list, spheres, seen) in
                        [(&cell.groups, &self.group_spheres, &mut own), (&cell.copies, &self.copy_spheres, &mut copies)]
                    {
                        for &k in list {
                            if let (Some(s), Some(flag)) = (spheres.get(k as usize), seen.get_mut(k as usize)) {
                                *flag = judge(*s) != Some(false);
                            }
                        }
                    }
                }
            }
        }
        let mut vertices: Vec<std::ops::Range<usize>> = Vec::new();
        for g in self.groups.iter().zip(&own).filter(|(_, seen)| **seen).map(|(g, _)| g) {
            match vertices.last_mut() {
                Some(prev) if g.range.start <= prev.end + GAP_TRIANGLES * 3 => prev.end = g.range.end,
                _ => vertices.push(g.range.clone()),
            }
        }
        let mut instances: Vec<std::ops::Range<usize>> = Vec::new();
        for (k, _) in copies.iter().enumerate().filter(|(_, seen)| **seen) {
            match instances.last_mut() {
                Some(prev) if prev.end == k => prev.end = k + 1,
                _ => instances.push(k..k + 1),
            }
        }
        Visible { vertices, instances }
    }

    /// How many triangles a card draws for `seen`, each copy's counted.
    pub fn cost(&self, seen: &Visible) -> usize {
        let own: usize = seen.vertices.iter().map(|r| r.len() / 3).sum();
        let copies: usize = self
            .shapes
            .iter()
            .map(|sh| {
                let first = seen.instances.partition_point(|r| r.end <= sh.instances.start);
                let n: usize = seen.instances[first..]
                    .iter()
                    .take_while(|r| r.start < sh.instances.end)
                    .map(|r| r.end.min(sh.instances.end) - r.start.max(sh.instances.start))
                    .sum();
                n * (sh.vertices.len() / 3)
            })
            .sum();
        own + copies
    }

    /// How far ahead of the camera the nearest of a sphere (from the origin) is: from the eye in perspective, else from the
    /// front of what the view reaches.
    pub fn nearness(&self, cam: &Camera, (middle, reach): (P3, f64)) -> f64 {
        let view = self.view(cam);
        let (back, target) = (view.back.map(f64::from), view.target.map(f64::from));
        let from = view.perspective.map_or(f64::from(view.depth), |p| f64::from(p.eye));
        from - dot(sub(middle, target), back) - reach
    }

    /// What a frame draws of `seen` in `budget` triangles: all of it if it fits; else the nearest groups and copies, in their
    /// order, up to the first that doesn't fit, and a box for each of the rest (its groups', in order, then its copies').
    pub fn nearest_first(&self, cam: &Camera, seen: &Visible, budget: usize) -> Nearest {
        self.nearest_first_held(cam, seen, budget, &|_| true)
    }

    /// [`nearest_first`](Self::nearest_first) where a card holds only the groups `held` says, by their vertices: the others stand
    /// in however near they are.
    pub fn nearest_first_held(
        &self,
        cam: &Camera,
        seen: &Visible,
        budget: usize,
        held: &dyn Fn(&std::ops::Range<usize>) -> bool,
    ) -> Nearest {
        let within = |runs: &[std::ops::Range<usize>], k: usize| {
            let at = runs.partition_point(|r| r.end <= k);
            runs.get(at).is_some_and(|r| r.contains(&k))
        };
        let all_held = self.groups.iter().filter(|g| within(&seen.vertices, g.range.start)).all(|g| held(&g.range));
        if all_held && self.cost(seen) <= budget {
            return Nearest { seen: seen.clone(), stand_ins: Vec::new() };
        }
        let shape_of = |k: usize| self.shapes.iter().position(|sh| sh.instances.contains(&k));
        // Each group and copy seen: how near, which, and its triangles.
        let mut items: Vec<(f64, bool, usize, usize)> = Vec::new();
        for (k, g) in self.groups.iter().enumerate().filter(|(_, g)| within(&seen.vertices, g.range.start) && held(&g.range)) {
            let sphere = self.group_spheres.get(k).copied().unwrap_or_default();
            items.push((self.nearness(cam, sphere), false, k, g.range.len() / 3));
        }
        for r in &seen.instances {
            for k in r.clone() {
                let tris = shape_of(k).and_then(|n| self.shapes.get(n)).map_or(0, |sh| sh.vertices.len() / 3);
                let sphere = self.copy_spheres.get(k).copied().unwrap_or_default();
                items.push((self.nearness(cam, sphere), true, k, tris));
            }
        }
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut own, mut copies) = (vec![false; self.groups.len()], vec![false; self.instances.len()]);
        let mut spent = 0usize;
        for &(_, copy, k, tris) in &items {
            if spent + tris > budget {
                break;
            }
            spent += tris;
            if let Some(flag) = if copy { copies.get_mut(k) } else { own.get_mut(k) } {
                *flag = true;
            }
        }
        let runs = |flags: &[bool], range: &dyn Fn(usize) -> std::ops::Range<usize>| {
            let mut out: Vec<std::ops::Range<usize>> = Vec::new();
            for (k, _) in flags.iter().enumerate().filter(|(_, f)| **f) {
                let r = range(k);
                match out.last_mut() {
                    Some(prev) if prev.end == r.start => prev.end = r.end,
                    _ => out.push(r),
                }
            }
            out
        };
        let vertices = runs(&own, &|k| self.groups.get(k).map_or(0..0, |g| g.range.clone()));
        let instances = runs(&copies, &|k| k..k + 1);
        // A box for each group and copy seen but not drawn: placed from the cube, at least a mm on each side.
        let boxed = |lo: P3, hi: P3, at: P3, axes: [P3; 3], owner: u32| {
            let size: P3 = std::array::from_fn(|a| (hi[a] - lo[a]).max(1.0 / dot(axes[a], axes[a]).sqrt().max(1e-9)));
            let corner: P3 = std::array::from_fn(|i| at[i] + (0..3).map(|a| lo[a] * axes[a][i]).sum::<f64>());
            Instance {
                at: corner.map(|v| v as f32),
                axes: std::array::from_fn(|a| mul(axes[a], size[a]).map(|v| v as f32)),
                owner,
                clear_owner: 0,
                planes: self.cube_planes,
            }
        };
        let mut stand_ins = Vec::new();
        for (g, _) in self.groups.iter().zip(&own).filter(|(g, drawn)| within(&seen.vertices, g.range.start) && !**drawn) {
            let owner = self.vertices.get(g.range.start).map_or(0, |v| v.owner);
            stand_ins.push(boxed(g.lo, g.hi, [0.0; 3], [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], owner));
        }
        for r in &seen.instances {
            for k in r.clone().filter(|k| !copies.get(*k).copied().unwrap_or(false)) {
                let (Some(c), Some((lo, hi))) = (self.instances.get(k), shape_of(k).and_then(|n| self.shape_boxes.get(n))) else {
                    continue;
                };
                stand_ins.push(boxed(*lo, *hi, c.at.map(f64::from), c.axes.map(|a| a.map(f64::from)), c.owner));
            }
        }
        Nearest { seen: Visible { vertices, instances }, stand_ins }
    }

    /// The vertices of the nearest group of `seen` that `held` says a card doesn't hold, the next to bring in.
    pub fn nearest_not_held(
        &self,
        cam: &Camera,
        seen: &Visible,
        held: &dyn Fn(&std::ops::Range<usize>) -> bool,
    ) -> Option<std::ops::Range<usize>> {
        let in_view = |k: usize| {
            let at = seen.vertices.partition_point(|r| r.end <= k);
            seen.vertices.get(at).is_some_and(|r| r.contains(&k))
        };
        self.groups
            .iter()
            .zip(&self.group_spheres)
            .filter(|(g, _)| in_view(g.range.start) && !held(&g.range))
            .min_by(|(_, a), (_, b)| self.nearness(cam, **a).total_cmp(&self.nearness(cam, **b)))
            .map(|(g, _)| g.range.clone())
    }

    /// The marks drawn over the surfaces: each shown level's plane and head, `tints` colouring (and showing all four edges of)
    /// those selected.
    pub fn marks(&self, cam: &Camera, tints: &[(Id, Rgb)]) -> Vec<LevelMarks> {
        self.marks_cut(cam, tints, self.section_box)
    }

    /// [`marks`](Self::marks), cut to section box `cut`, as the processor's picture cuts them.
    pub fn marks_cut(&self, cam: &Camera, tints: &[(Id, Rgb)], cut: Option<(P3, P3)>) -> Vec<LevelMarks> {
        let color = |id: Id| {
            let own = tints.iter().find(|(t, _)| *t == id).map(|(_, c)| *c);
            own.map(|c| (c, true)).or_else(|| Some((*self.level_colors.get(&id)?, false)))
        };
        let mut marks = match cut {
            Some(b) => level_marks(&levels_in(&self.levels, b), cam, &color),
            None => level_marks(&self.levels, cam, &color),
        };
        let styled = |id: Id| {
            let s = self.box_styles.get(&id)?.clone();
            Some(BoxStyle { color: tints.iter().find(|(t, _)| *t == id).map_or(s.color, |(_, c)| *c), ..s })
        };
        marks.extend(box_marks(&self.boxes, cam, cut, &styled));
        marks
    }

    /// What the hierarchy is over: each triangle drawn of its own, then each copy, as boxes.
    fn boxes(&self) -> Vec<(P3, P3)> {
        let shapes: Vec<(P3, P3)> = self.locals.iter().map(|l| bounds(l.tris.iter().flatten()).unwrap_or_default()).collect();
        let copy = |c: &Copy| {
            let local = shapes.get(c.shape).copied().unwrap_or_default();
            let [lo, hi] = c.place.bounds([local.0, local.1]);
            (lo, hi)
        };
        let wire = |w: &Wire| bounds(w.ends.iter()).unwrap_or_default();
        let own = |t: &Tri| bounds(t.p.iter()).unwrap_or_default();
        match (self.tris.len() >= Bvh::APART).then(super::render_pool).flatten() {
            Some(pool) => pool.install(|| {
                use rayon::prelude::*;
                let mut out = Vec::with_capacity(self.tris.len() + self.copies.len() + self.wires.len());
                out.par_extend(self.tris.par_iter().map(own));
                out.par_extend(self.copies.par_iter().map(copy));
                out.par_extend(self.wires.par_iter().map(wire));
                out
            }),
            None => self.tris.iter().map(own).chain(self.copies.iter().map(copy)).chain(self.wires.iter().map(wire)).collect(),
        }
    }

    fn bvh(&self) -> &Bvh {
        self.bvh.get_or_init(|| Bvh::over(&self.boxes(), &|| false).unwrap_or_else(Bvh::empty))
    }

    fn dot_boxes(&self) -> Vec<(P3, P3)> {
        self.dots.iter().map(|d| (d.at, d.at)).collect()
    }

    fn dot_bvh(&self) -> &Bvh {
        self.dot_bvh.get_or_init(|| Bvh::over(&self.dot_boxes(), &|| false).unwrap_or_else(Bvh::empty))
    }

    /// Build the picking hierarchy while the mesh is still on a view worker.
    pub fn prepare_picking(&self) {
        if let Some(under) = &self.under {
            under.mesh.prepare_picking();
        }
        self.bvh();
        self.dot_bvh();
    }

    /// Build the hierarchy while a worker owns this mesh, abandoning a superseded snapshot.
    pub fn prepare_picking_cancellable(&self, cancelled: &(dyn Fn() -> bool + Sync)) -> bool {
        if self.under.as_ref().is_some_and(|u| !u.mesh.prepare_picking_cancellable(cancelled)) {
            return false;
        }
        if self.bvh.get().is_some() {
            return true;
        }
        if cancelled() {
            return false;
        }
        let local = |local: &Local| {
            if local.bvh.get().is_none() {
                let Some(bvh) = Bvh::over(&local.boxes(), cancelled) else { return false };
                let _ = local.bvh.set(bvh);
            }
            true
        };
        let locals = match (self.locals.len() >= 64).then(super::render_pool).flatten() {
            Some(pool) => pool.install(|| {
                use rayon::prelude::*;
                self.locals.par_iter().all(local)
            }),
            None => self.locals.iter().all(local),
        };
        if !locals {
            return false;
        }
        let Some(bvh) = Bvh::over(&self.boxes(), cancelled) else { return false };
        let Some(dots) = Bvh::over(&self.dot_boxes(), cancelled) else { return false };
        if cancelled() {
            return false;
        }
        let _ = self.bvh.set(bvh);
        let _ = self.dot_bvh.set(dots);
        true
    }

    /// What the picture shows at pixel `(x, y)`: the nearest surface there (the first drawn where two are as near), and over it
    /// a level's mark where nothing nearer hides it, as the CPU picture's picks do.
    pub fn pick(&self, cam: &Camera, tints: &[(Id, Rgb)], x: f64, y: f64) -> Option<Hit> {
        self.pick_cut(cam, tints, self.section_box, x, y)
    }

    /// [`pick`](Self::pick) through section box `cut`, whichever box the mesh was made under.
    pub fn pick_cut(&self, cam: &Camera, tints: &[(Id, Rgb)], cut: Option<(P3, P3)>, x: f64, y: f64) -> Option<Hit> {
        self.pick_capped(cam, tints, cut, None, (x, y))
    }

    /// What the picture shows through `cut`, including the caps actually drawn with it.
    pub fn pick_capped(
        &self,
        cam: &Camera,
        tints: &[(Id, Rgb)],
        cut: Option<(P3, P3)>,
        caps: Option<&CapPicker>,
        at: (f64, f64),
    ) -> Option<Hit> {
        self.seen(cam, tints, cut, caps, at).map(|(hit, _)| hit).filter(|h| !crate::link::is_linked(h.id))
    }

    /// The surface the line of sight through pixel `(x, y)` meets where the picture shows it, as
    /// [`Scene::surface_in`](super::Scene::surface_in) finds it in the processor's picture: a triangle's, or a level's plane where
    /// what [`pick`](Self::pick) finds is the level's mark.
    pub fn surface(&self, cam: &Camera, tints: &[(Id, Rgb)], x: f64, y: f64) -> Option<Surface> {
        self.surface_cut(cam, tints, self.section_box, x, y)
    }

    /// [`surface`](Self::surface) through section box `cut`, whichever box the mesh was made under.
    pub fn surface_cut(&self, cam: &Camera, tints: &[(Id, Rgb)], cut: Option<(P3, P3)>, x: f64, y: f64) -> Option<Surface> {
        self.surface_capped(cam, tints, cut, None, (x, y))
    }

    /// The picked surface of the picture, including its displayed caps.
    pub fn surface_capped(
        &self,
        cam: &Camera,
        tints: &[(Id, Rgb)],
        cut: Option<(P3, P3)>,
        caps: Option<&CapPicker>,
        at: (f64, f64),
    ) -> Option<Surface> {
        match self.seen(cam, tints, cut, caps, at)? {
            (hit, Some(p)) => surface_of(cam, at, hit.id, &p),
            (hit, None) => on_level(&self.levels, cam, at, hit.id),
        }
    }

    /// What the picture through section box `cut` shows at pixel `(x, y)`, linked or not, and the triangle it is as the picture
    /// places it (none for a level's mark, a scan's point or a wireframe's line).
    fn seen(
        &self,
        cam: &Camera,
        tints: &[(Id, Rgb)],
        cut: Option<(P3, P3)>,
        caps: Option<&CapPicker>,
        (x, y): (f64, f64),
    ) -> Option<(Hit, Option<[P3; 3]>)> {
        let (w, h) = (f64::from(cam.width), f64::from(cam.height));
        if !(x >= 0.0 && y >= 0.0 && x < w && y < h) {
            return None;
        }
        if self.wireframe {
            return self.pick_wire(cam, tints, cut, (x.floor() as i64, y.floor() as i64)).map(|hit| (hit, None));
        }
        let centre = (x.floor() + 0.5, y.floor() + 0.5);
        let (mut opaque, clear) = self.nearest(cam, cut, centre);
        // The card draws caps after its opaque surfaces against the same depth buffer.
        if let Some(cap) = caps.filter(|_| cut.is_some()).and_then(|caps| caps.nearest(cam, centre))
            && opaque.is_none_or(|(depth, ..)| cap.0 > depth)
        {
            opaque = Some(cap);
        }
        // A level's mark is hidden by what is opaque only, as the processor's are.
        let behind = opaque.map_or(f64::NEG_INFINITY, |(z, ..)| f64::from(z));
        // A surface seen through shows where it is nearer than anything opaque.
        let seen = clear.filter(|(z, ..)| opaque.is_none_or(|(d, ..)| *z > d)).or(opaque);
        let mut hit = seen.map(|(_, hit, tri)| (hit, tri));
        for marks in self.marks_cut(cam, tints, cut) {
            let at = P2(centre.0, centre.1);
            let on_line = marks.lines.iter().find_map(|([a, b], wide)| covers((cam.project(*a), cam.project(*b)), *wide, centre));
            let head: Vec<_> = marks.head.iter().map(|p| cam.project(*p)).collect();
            let ring: Vec<P2> = head.iter().map(|(x, y, _)| P2(*x, *y)).collect();
            let whole = ring.iter().all(|q| q.0.is_finite() && q.1.is_finite());
            let on_head = (whole && geom::contains(&ring, at)).then(|| head.iter().map(|p| p.2).sum::<f64>() / 4.0);
            if on_line.or(on_head).is_some_and(|z| behind <= z + cam.slack(1.5, z)) {
                hit = Some((Hit { id: marks.id, face: "" }, None));
            }
        }
        hit
    }

    /// The line a wireframe's pixel `at` picks: of those drawn within two pixels of it, the last drawn, what is tinted being
    /// drawn after the rest, as the processor's picture finds it.
    fn pick_wire(&self, cam: &Camera, tints: &[(Id, Rgb)], cut: Option<(P3, P3)>, at: (i64, i64)) -> Option<Hit> {
        let size = (cam.width.clamp(1, super::MAX_SIDE) as usize, cam.height.clamp(1, super::MAX_SIDE) as usize);
        let centre = (at.0 as f64 + 0.5, at.1 as f64 + 0.5);
        let project = cam.projector();
        // Two pixels and the one a line's point is floored in.
        let misses = |b: (P3, P3)| outside(&project, b, centre, 3.0);
        let owner = |w: &Wire| self.owner_at(w.owner);
        let tinted = |id: Id| tints.iter().any(|(t, _)| *t == id);
        let mut best: Option<(bool, usize)> = None;
        self.bvh().walk(&|n| (n.lo, n.hi), &misses, &mut |i| {
            let Some(wire) = self.wires.get(i) else { return };
            let key = (owner(wire).is_some_and(|o| tinted(o.id)), i);
            if best.is_some_and(|b| b >= key) {
                return;
            }
            let Some((p, q, _, _)) = super::wire_line(cam, cut, wire.ends, size) else { return };
            if super::wire_pixels(p, q).any(|(px, py)| (px - at.0).abs() <= 2 && (py - at.1).abs() <= 2) {
                best = Some(key);
            }
        });
        let wire = self.wires.get(best?.1)?;
        Some(Hit { id: owner(wire)?.id, face: wire.face })
    }

    /// The point of the model's surface the picture through `cam` shows at pixel `(x, y)`: the nearest surface there, seen
    /// through as `pick` sees it. None where there's nothing, and in a wireframe, which has no surfaces.
    pub fn point(&self, cam: &Camera, x: f64, y: f64) -> Option<P3> {
        let (w, h) = (f64::from(cam.width), f64::from(cam.height));
        if self.wireframe || !(x >= 0.0 && y >= 0.0 && x < w && y < h) {
            return None;
        }
        let centre = (x.floor() + 0.5, y.floor() + 0.5);
        let (opaque, clear) = self.nearest(cam, self.section_box, centre);
        let seen = clear.filter(|(z, ..)| opaque.is_none_or(|(d, ..)| *z > d)).or(opaque);
        seen.map(|(z, ..)| cam.at_depth(centre, f64::from(z)))
    }

    /// The nearest opaque triangle covering the centre of a pixel, and the nearest seen through, as the CPU's rasterizer finds
    /// them: how near, as an f32 as it keeps it, what it is and its triangle as placed (none for a scan's point). The first of
    /// triangles as near, in the scene, wins; and of a patch and what it lies over, what lies under, which is drawn first.
    fn nearest(&self, cam: &Camera, cut: Option<(P3, P3)>, at: (f64, f64)) -> (Found, Found) {
        let own = self.nearest_but(cam, cut, at, None);
        let Some(under) = &self.under else { return own };
        let below = under.mesh.nearest_but(cam, cut, at, Some(&under.gone));
        let nearer = |below: Found, own: Found| match (below, own) {
            (Some(a), Some(b)) => Some(if b.0 > a.0 { b } else { a }),
            (a, b) => a.or(b),
        };
        (nearer(below.0, own.0), nearer(below.1, own.1))
    }

    /// [`nearest`](Self::nearest) of this mesh's own triangles, copies and dots, but those of the elements in `gone`.
    fn nearest_but(&self, cam: &Camera, cut: Option<(P3, P3)>, (x, y): (f64, f64), gone: Option<&BTreeSet<Id>>) -> (Found, Found) {
        let gone = |id: Id| gone.is_some_and(|g| g.contains(&id));
        let bvh = self.bvh();
        // Opaque, then seen through.
        let mut found: [Candidate; 2] = [None, None];
        let project = cam.projector();
        // What the section box keeps, asked as the processor's picture asks it.
        let cut = cut.map(|b| Boxed::new(cam, b));
        let misses = |b: (P3, P3)| outside(&project, b, (x, y), 1e-6);
        let mut test = |p: &[P3; 3], clear: bool, key: usize, hit: Hit, lining: bool| {
            if cut.as_ref().is_some_and(|k| k.misses_corners(p)) {
                return;
            }
            // In front of the eye, as the processor cuts it.
            let (parts, count) = project.in_front(p);
            for part in parts.iter().take(count) {
                let Some(z) = geom::depth_at(weighed(p, part).map(|q| project.at(q)), (x, y)) else { continue };
                if cut.as_ref().is_some_and(|k| !k.keeps(x, y, z)) {
                    continue;
                }
                let mut translucent = clear;
                if let Some((sampler, uv)) = self.masks.get(&(key as u32)) {
                    let at = cam.point_at((x, y), z);
                    let foot = 1. / project.px_per_mm(project.ahead(at));
                    if let Some(alpha) = uv.opacity(*p, at, sampler, foot) {
                        match alpha {
                            0 => continue,
                            255 => {}
                            _ => translucent = true,
                        }
                    }
                }
                let z = super::lining::display_depth(z, lining);
                let found = &mut found[usize::from(translucent)];
                if found.is_none_or(|(d, j, ..)| z > d || z == d && key < j) {
                    *found = Some((z, key, hit, Some(*p)));
                }
            }
        };
        let own = self.tris.len();
        bvh.walk(&|n| (n.lo, n.hi), &misses, &mut |i| {
            if let Some(t) = self.tris.get(i) {
                if !gone(t.id) {
                    test(&t.p, t.clear, t.key as usize, t.hit(), t.lining);
                }
            } else if let Some(copy) = i.checked_sub(own).and_then(|k| self.copies.get(k)).filter(|c| !gone(c.place.owner))
                && let Some(local) = self.locals.get(copy.shape)
            {
                // Its shape's hierarchy, each box placed as the copy is.
                let placed = |n: &Node| {
                    let [lo, hi] = copy.place.bounds([n.lo, n.hi]);
                    (lo, hi)
                };
                local.bvh().walk(&placed, &misses, &mut |k| {
                    if let Some(t) = local.tris.get(k) {
                        let hit = Hit { id: copy.place.owner, face: local.faces.get(k).copied().unwrap_or("") };
                        let (clear, key) = (local.clear.get(k).copied().unwrap_or(false), local.keys.get(k).copied().unwrap_or(k));
                        test(&t.map(|q| copy.place.place(q)), clear, copy.key + key, hit, false);
                    }
                });
            }
        });
        // The points, drawn after the opaque surfaces and hiding as they do: where one is nearer than all of them, the first of
        // those as near. A dot reaches a pixel and a half from its point.
        let size = (cam.width.clamp(1, super::MAX_SIDE) as usize, cam.height.clamp(1, super::MAX_SIDE) as usize);
        let pixel = (x.floor() as i64, y.floor() as i64);
        // Opaque, then seen through.
        let mut points: [Option<(f32, usize)>; 2] = [None, None];
        let near_dot = |b: (P3, P3)| outside(&project, b, (x, y), 2.0);
        self.dot_bvh().walk(&|n| (n.lo, n.hi), &near_dot, &mut |i| {
            let Some(dot) = self.dots.get(i).filter(|d| cut.as_ref().is_none_or(|k| k.holds(d.at))) else { return };
            if self.owner_at(dot.owner).is_some_and(|o| gone(o.id)) {
                return;
            }
            let seen = project.at(dot.at);
            let Some((x0, y0)) = super::dot_at(seen, size) else { return };
            let wide = super::DOT as i64;
            if (x0..x0 + wide).contains(&pixel.0) && (y0..y0 + wide).contains(&pixel.1) {
                let z = seen.2 as f32;
                let point = &mut points[usize::from(i >= self.clear_dots_from)];
                if point.is_none_or(|(d, j)| z > d || z == d && i < j) {
                    *point = Some((z, i));
                }
            }
        });
        for (k, point) in points.into_iter().enumerate() {
            if let Some((z, i)) = point.filter(|(z, _)| found[k].is_none_or(|(d, ..)| *z > d))
                && let Some(id) = self.dots.get(i).and_then(|d| self.owner_at(d.owner))
            {
                found[k] = Some((z, usize::MAX, Hit { id: id.id, face: "" }, None));
            }
        }
        let hit = |f: Option<(f32, usize, Hit, Option<[P3; 3]>)>| f.map(|(z, _, hit, tri)| (z, hit, tri));
        (hit(found[0]), hit(found[1]))
    }
}

/// Cull a picking BVH node against the four planes through the cursor's
/// pixel rectangle. Projecting the corners cannot reject nodes that cross
/// the eye, and used to visit every triangle *behind* an interior camera.
pub(super) fn outside(project: &super::Projector, (lo, hi): (P3, P3), (x, y): (f64, f64), margin: f64) -> bool {
    let c = sub(mul(add(lo, hi), 0.5), project.target);
    let half = mul(sub(hi, lo), 0.5);
    let radius = |n: P3| dot(n.map(f64::abs), half);
    let (u, v) = (x - project.middle.0, project.middle.1 - y);
    if let Some((f, eye)) = project.eye {
        let depth = eye - dot(c, project.back);
        if depth + radius(project.back) < NEAR - 1e-6 {
            return true;
        }
        let misses = |axis, at: f64| {
            let a = mul(axis, f);
            let offset = dot(c, a);
            let (left, right) = (at - margin, at + margin);
            // x*f >= left*depth and x*f <= right*depth for at least one
            // point in the box. Bound the linear forms before dividing.
            offset - left * depth < -radius(add(a, mul(project.back, left))) - 1e-5
                || offset - right * depth > radius(add(a, mul(project.back, right))) + 1e-5
        };
        misses(project.right, u) || misses(project.up, v)
    } else {
        let misses = |axis, at: f64| (dot(c, axis) * project.scale - at).abs() > radius(axis) * project.scale.abs() + margin + 1e-7;
        misses(project.right, u) || misses(project.up, v)
    }
}

/// How near the camera a line from `a` to `b` (each a pixel and its nearness) is where it covers the pixel whose centre is
/// `(x, y)`, drawn `wide` pixels wide as the picture's `outline` does: a sample of it, one to the pixel along its longer side,
/// stamps the pixels within `wide / 2` of it, so the pixel is covered where a sample lies within that of its centre.
fn covers((a, b): ((f64, f64, f64), (f64, f64, f64)), wide: u8, (x, y): (f64, f64)) -> Option<f64> {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil();
    if !steps.is_finite() || steps > 4.0 * f64::from(super::MAX_SIDE) {
        return None;
    }
    let steps = steps.max(1.0);
    let half = f64::from(wide) / 2.0;
    // The samples whose longer-side coordinate is within `half` of the centre's.
    let (along, at, step) =
        if (b.0 - a.0).abs() >= (b.1 - a.1).abs() { (a.0, x, (b.0 - a.0) / steps) } else { (a.1, y, (b.1 - a.1) / steps) };
    let (first, last) = if step.abs() < 1e-12 {
        (0.0, steps)
    } else {
        let (i, j) = ((at - half - along) / step, (at + half - along) / step);
        (i.min(j).floor().max(0.0), i.max(j).ceil().min(steps))
    };
    (first as u64..=last as u64).find_map(|i| {
        let t = i as f64 / steps;
        let (sx, sy, sz) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        let inside = |s: f64, c: f64| s >= c - half && s < c + half;
        (inside(sx, x) && inside(sy, y)).then_some(sz)
    })
}

impl Bvh {
    pub(super) fn empty() -> Bvh {
        Bvh { nodes: Vec::new(), order: Vec::new() }
    }

    /// The hierarchy over `boxes`; none when `cancelled`. Made on the render threads where it is big, node for node the one
    /// made on one thread: each node's place is known from how many it holds ([`Bvh::nodes_for`]), so the two halves of a node
    /// are made apart, each into its own places.
    pub(super) fn over(boxes: &[(P3, P3)], cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Bvh> {
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        let empty = Node { lo: [0.0; 3], hi: [0.0; 3], first: 0, count: 0, children: None };
        let mut nodes: Vec<Node> = (0..if boxes.is_empty() { 0 } else { Self::nodes_for(boxes.len()) }).map(|_| empty.clone()).collect();
        if !boxes.is_empty() {
            let pool = (boxes.len() >= Self::APART).then(super::render_pool).flatten();
            let made = match pool {
                Some(pool) => pool.install(|| Self::build(boxes, &mut nodes, &mut order, 0, 0, true, cancelled)),
                None => Self::build(boxes, &mut nodes, &mut order, 0, 0, false, cancelled),
            };
            made?;
        }
        Some(Bvh { nodes, order })
    }

    /// The fewest items whose node's two halves are made on two threads.
    const APART: usize = 16_384;

    /// How many nodes a node over `count` items has, itself and all under it.
    fn nodes_for(count: usize) -> usize {
        Self::nodes_for_two(count).0
    }

    /// [`Bvh::nodes_for`] `n` items and `n + 1`, from those for half as many: a step for each halving.
    fn nodes_for_two(n: usize) -> (usize, usize) {
        if n < 8 {
            return (1, 1);
        }
        if n == 8 {
            // Nine split into four and five.
            return (1, 3);
        }
        let (a, b) = Self::nodes_for_two(n / 2);
        if n.is_multiple_of(2) { (1 + 2 * a, 1 + a + b) } else { (1 + a + b, 1 + 2 * b) }
    }

    /// The node over `order` (which starts at `first` of the whole order), split in two at the middle of its longest side
    /// while it holds more than 8, into `nodes` (which starts at node `at`): it first, then its first half's nodes, then its
    /// second's.
    fn build(
        boxes: &[(P3, P3)],
        nodes: &mut [Node],
        order: &mut [usize],
        first: usize,
        at: usize,
        apart: bool,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<()> {
        if cancelled() {
            return None;
        }
        let count = order.len();
        let corners = order.iter().filter_map(|&i| boxes.get(i)).flat_map(|(lo, hi)| [lo, hi]);
        let (lo, hi) = bounds(corners).unwrap_or(([0.0; 3], [0.0; 3]));
        let (node, below) = nodes.split_first_mut()?;
        *node = Node { lo, hi, first, count, children: None };
        if count > 8 {
            let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(0);
            let centre = |i: usize| boxes.get(i).map_or(0.0, |(lo, hi)| lo[axis] + hi[axis]);
            order.select_nth_unstable_by(count / 2, |&a, &b| centre(a).total_cmp(&centre(b)).then(a.cmp(&b)));
            let half = count / 2;
            let left = Self::nodes_for(half);
            node.children = Some([at + 1, at + 1 + left]);
            let (low, high) = order.split_at_mut(half);
            let (low_nodes, high_nodes) = below.split_at_mut(left);
            let low_half = |n: &mut [Node], o: &mut [usize]| Self::build(boxes, n, o, first, at + 1, apart, cancelled);
            let high_half = |n: &mut [Node], o: &mut [usize]| Self::build(boxes, n, o, first + half, at + 1 + left, apart, cancelled);
            if apart && count >= Self::APART {
                let (a, b) = rayon::join(|| low_half(low_nodes, low), || high_half(high_nodes, high));
                a?;
                b?;
            } else {
                low_half(low_nodes, low)?;
                high_half(high_nodes, high)?;
            }
        }
        Some(())
    }

    /// Each item in a leaf whose box, as `bounds` gives it, the pixel isn't outside of (`misses`).
    /// The items in leaves `reach` says a line of sight reaches, nearest first: `reach` gives how near a box may come (none where
    /// the line misses it), and `leaf` takes an item and gives how near the nearest found yet is, or none to stop. A box no
    /// nearer than that is left, so a line of sight through a big model meets only what is in front.
    pub(super) fn walk_nearest(
        &self,
        bounds: &dyn Fn(&Node) -> (P3, P3),
        reach: &dyn Fn((P3, P3)) -> Option<f64>,
        leaf: &mut dyn FnMut(usize) -> Option<f64>,
    ) {
        struct Near(f64, usize);
        impl PartialEq for Near {
            fn eq(&self, other: &Self) -> bool {
                self.cmp(other) == std::cmp::Ordering::Equal
            }
        }
        impl Eq for Near {}
        impl PartialOrd for Near {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for Near {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                self.0.total_cmp(&other.0).then(other.1.cmp(&self.1))
            }
        }
        let mut best = f64::NEG_INFINITY;
        let mut queue = std::collections::BinaryHeap::new();
        if let Some(z) = self.nodes.first().and_then(|n| reach(bounds(n))) {
            queue.push(Near(z, 0));
        }
        // A little slack, as a triangle's nearness at a pixel is weighed from its corners'.
        let beaten = |z: f64, best: f64| z < best - 1e-9 * (1.0 + best.abs());
        while let Some(Near(z, n)) = queue.pop() {
            if beaten(z, best) {
                break;
            }
            let Some(node) = self.nodes.get(n) else { continue };
            if let Some(children) = node.children {
                for c in children {
                    if let Some(z) = self.nodes.get(c).and_then(|n| reach(bounds(n))).filter(|z| !beaten(*z, best)) {
                        queue.push(Near(z, c));
                    }
                }
                continue;
            }
            for &i in self.order.get(node.first..node.first + node.count).unwrap_or_default() {
                let Some(z) = leaf(i) else { return };
                best = best.max(z);
            }
        }
    }

    pub(super) fn walk(&self, bounds: &dyn Fn(&Node) -> (P3, P3), misses: &dyn Fn((P3, P3)) -> bool, leaf: &mut dyn FnMut(usize)) {
        let mut stack = if self.nodes.is_empty() { Vec::new() } else { vec![0usize] };
        while let Some(n) = stack.pop() {
            let Some(node) = self.nodes.get(n) else { continue };
            if misses(bounds(node)) {
                continue;
            }
            if let Some(children) = node.children {
                stack.extend(children);
                continue;
            }
            for &i in self.order.get(node.first..node.first + node.count).unwrap_or_default() {
                leaf(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interior_picks_reject_behind_the_eye_but_keep_the_near_slice_and_cursor_margin() {
        let camera = Camera::at([0.; 3], [0., 100000., 0.], 36., 1000, 800);
        let project = camera.projector();
        let misses = |lo, hi, r| outside(&project, (lo, hi), (500., 400.), r);
        assert!(misses([-3., -100., -1.], [3., -5., 1.], 0.));
        assert!(misses([5., -100., -1.], [10., 500., 1.], 1.));
        assert!(!misses([-3., -100., -1.], [3., 10., 1.], 0.));
        assert!(!misses([5., -100., -1.], [10., 500., 1.], 10.));
        for a in [0., 47., 139., 270.] {
            let cam = Camera { azimuth: a, elevation: -25., ..camera };
            for p in [[0., 0., 0.], [150., 50., 500.], [-500., -100., 30.]] {
                let (x, y, _) = cam.project(p);
                assert!(!outside(&cam.projector(), (p, p), (x, y), 0.));
            }
        }
    }

    #[test]
    fn shared_shape_vertices_check_every_word_even_when_the_sample_matches() {
        let v = Vertex { position: [0.; 3], normal: [0., 0., 1.], face: [0., 0., 1.], color: 7, owner: 0, plane: 0, tex: 0 };
        let mut vertices = Vec::new();
        let mut seen = super::super::QuickMap::default();
        let mut add = |middle: Vertex| {
            let start = vertices.len();
            vertices.extend([v, middle, v, v, v, v]);
            share_vertices(&mut vertices, start, &mut seen)
        };
        let other = Vertex { position: [-0., 0., 0.], ..v };
        assert_eq!(add(v), 0..6);
        assert_eq!(add(other), 6..12);
        assert_eq!(add(Vertex { tex: 2, ..v }), 12..18);
        assert_eq!(add(other), 6..12);
        assert_eq!(add(v), 0..6);
        assert_eq!(vertices.len(), 18);
    }

    #[test]
    fn a_hierarchy_made_on_many_threads_is_node_for_node_the_one_made_on_one() {
        fn direct(n: usize) -> usize {
            if n > 8 { 1 + direct(n / 2) + direct(n - n / 2) } else { 1 }
        }
        for n in (0..2000).chain([16_383, 16_384, 16_385, 100_001]) {
            assert_eq!(Bvh::nodes_for(n), direct(n), "{n} items");
        }
        // Boxes in a jumble, many alike so ties are broken by place.
        let boxes: Vec<(P3, P3)> = (0..70_001u64)
            .map(|i| {
                let h = i.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
                let p = [(h % 997) as f64, (h / 997 % 89) as f64, (i % 7) as f64];
                (p, p.map(|v| v + (h % 5) as f64))
            })
            .collect();
        let one = {
            let mut order: Vec<usize> = (0..boxes.len()).collect();
            let empty = Node { lo: [0.0; 3], hi: [0.0; 3], first: 0, count: 0, children: None };
            let mut nodes = vec![empty; Bvh::nodes_for(boxes.len())];
            Bvh::build(&boxes, &mut nodes, &mut order, 0, 0, false, &|| false).unwrap();
            Bvh { nodes, order }
        };
        let many = Bvh::over(&boxes, &|| false).unwrap();
        assert!(one.nodes == many.nodes && one.order == many.order, "the same hierarchy");
        assert!(Bvh::over(&boxes, &|| true).is_none(), "abandoned");
    }
}
