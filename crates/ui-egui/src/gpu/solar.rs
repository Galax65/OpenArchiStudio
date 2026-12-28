//! A directional depth map, as in BIMCraft 235662744 and 5d5de80bf. Here the
//! card also builds the map from the same resident vertices and instances.
//! Turning the camera, zooming and changing selection reuse it. Editing the
//! mesh or the cut invalidates it, including faces formerly in the base.
use super::*;

pub(super) struct Pass {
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

impl Pass {
    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        globals: &wgpu::Buffer,
        base: &Uploaded,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), String> {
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
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &group, &[]);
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
