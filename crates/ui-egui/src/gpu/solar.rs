//! A directional depth map, as in BIMCraft 235662744 and 5d5de80bf. Here the
//! card also builds the map from the same resident vertices and instances.
//! Turning the camera, zooming and changing selection reuse it. Editing the
//! mesh or the cut invalidates it, including faces formerly in the base.
use super::*;

pub(super) struct Pass {
    pub clear: wgpu::RenderPipeline,
    pub group: wgpu::BindGroupLayout,
    pub own: wgpu::RenderPipeline,
    pub copies: wgpu::RenderPipeline,
}

pub(super) fn side(device: &wgpu::Device, mesh: &Mesh) -> u32 {
    if mesh.solar.is_none() || mesh.under.is_some() {
        return 1;
    }
    let size = ((mesh.radius / 10.).clamp(1024., 4096.) as u32).next_power_of_two();
    size.min(device.limits().max_texture_dimension_2d)
}

pub(super) fn map(device: &wgpu::Device, mesh: &Mesh) -> wgpu::TextureView {
    let side = side(device, mesh);
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("solar depth"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// Depth outside the footprints of the old and new patches survives an edit.
/// The rectangle is in the light's view, so moving a caster also fixes its
/// shadow on receivers far away. Based on BIMCraft 235662744 and 5d5de80bf.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Projection {
    pub cut: Cut,
    pub radius: f32,
    pub sun: [f32; 3],
}

#[derive(Clone, Copy, Default)]
pub(super) struct History {
    pub projection: Option<Projection>,
    pub area: Option<[u32; 4]>,
    pub dirty: bool,
}

impl Projection {
    /// Match sun_clip in gpu.wgsl. Use all eight corners, outward rounding
    /// and a two-texel guard for single-precision positions and instances.
    pub fn footprint(self, mesh: &Mesh, size: u32) -> Option<[u32; 4]> {
        let [lo, hi] = mesh.under.as_ref()?.changed_bounds?;
        let [x, y, z] = self.sun;
        let r = if z.abs() > 0.99 { [z, 0., -x] } else { [-y, x, 0.] };
        let norm = r[0].hypot(r[1]).hypot(r[2]);
        let [a, b, c] = r.map(|v| v / norm);
        let right = [a, b, c];
        let up = [y * c - z * b, z * a - x * c, x * b - y * a];
        let dot = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        let mut area = [size, size, 0, 0];
        for i in 0..8 {
            let p = std::array::from_fn(|j| ((if i & (1 << j) == 0 { lo[j] } else { hi[j] }) - mesh.origin[j]) as f32 / self.radius);
            let xy = [dot(p, right), -dot(p, up)];
            for (k, v) in xy.into_iter().enumerate() {
                let t = (v + 1.) * 0.5 * size as f32;
                if !t.is_finite() {
                    return Some([0, 0, size, size]);
                }
                area[k] = area[k].min((t.floor() - 2.) as u32);
                area[k + 2] = area[k + 2].max(((t.ceil() + 2.) as u32).min(size));
            }
        }
        Some(area)
    }
}

impl History {
    /// None means clear the entire texture. An empty rectangle means
    /// both patches are outside the map or have no geometry.
    pub(super) fn region(&self, next: &Self, size: u32) -> Option<[u32; 4]> {
        if self.projection != next.projection {
            return None;
        }
        let [mut x, mut y, mut end_x, mut end_y] = [size, size, 0, 0];
        for [l, t, r, b] in [self.area, next.area].into_iter().flatten() {
            if l < r && t < b {
                x = x.min(l);
                y = y.min(t);
                end_x = end_x.max(r);
                end_y = end_y.max(b);
            }
        }
        let (w, h) = (end_x.saturating_sub(x), end_y.saturating_sub(y));
        (u64::from(w) * u64::from(h) * 2 < u64::from(size).pow(2)).then_some([x, y, w, h])
    }
}

impl Pass {
    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        globals: &wgpu::Buffer,
        base: &Uploaded,
        encoder: &mut wgpu::CommandEncoder,
        next: &History,
    ) -> Result<(), String> {
        let region = base.shadows.region(next, side(device, &base.mesh));
        if matches!(region, Some([_, _, 0, _] | [_, _, _, 0])) {
            return Ok(());
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("solar depth"),
            layout: &self.group,
            entries: &[entry(0, globals), entry(1, &base.owners)],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("solar depth"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &base.shadow,
                depth_ops: Some(wgpu::Operations {
                    load: if region.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(0.) },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &group, &[]);
        if let Some([x, y, width, height]) = region {
            pass.set_scissor_rect(x, y, width, height);
            pass.set_pipeline(&self.clear);
            pass.draw(0..3, 0..1);
        }
        for up in std::iter::once(base).chain(base.over.iter().map(|o| o.up.as_ref())) {
            // Off-screen casters matter. Never publish shadows from an incomplete upload.
            pass.set_pipeline(&self.own);
            for (k, part) in spans(up.vertices.per, 0..up.count) {
                let Some(Some(buffer)) = up.vertices.buffers.get(k) else { return Err(TOO_LITTLE.into()) };
                pass.set_vertex_buffer(0, buffer.slice(..));
                if let Some(Some(index)) = up.vertices.indices.get(k) {
                    pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(part, 0, 0..1);
                } else {
                    pass.draw(part, 0..1);
                }
            }
            if let Some(vertices) = &up.shape_vertices {
                pass.set_pipeline(&self.copies);
                pass.set_vertex_buffer(0, vertices.slice(..));
                for shape in &up.mesh.shapes {
                    let corners = shape.vertices.start as u32..shape.vertices.end as u32;
                    for (k, part) in spans(up.instances_per, shape.instances.start as u64..shape.instances.end as u64) {
                        pass.set_vertex_buffer(1, up.instances[k].slice(..));
                        pass.draw(corners.clone(), part);
                    }
                }
            }
        }
        Ok(())
    }
}
