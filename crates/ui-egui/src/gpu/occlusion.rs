//! Conservative same-frame occlusion of repeated shapes. Opaque, non-instanced
//! geometry is already in the depth buffer. Never use a previous frame's depth.
use super::{Gpu, INSTANCE, Mesh, Targets, Uploaded, entry, put, put_words, wgpu};
use std::sync::{Arc, Weak};
use wgpu::BufferUsages as Usage;

pub(super) fn features() -> wgpu::Features {
    wgpu::Features::INDIRECT_FIRST_INSTANCE | wgpu::Features::MULTI_DRAW_INDIRECT_COUNT
}

pub(super) fn supported(adapter: &wgpu::Adapter) -> bool {
    let info = adapter.get_info();
    info.device_type != wgpu::DeviceType::Cpu
        && adapter.features().contains(features())
        && adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION | wgpu::DownlevelFlags::COMPUTE_SHADERS)
        && matches!(info.backend, wgpu::Backend::Vulkan | wgpu::Backend::Dx12)
}

pub(super) struct Culler {
    reduce: wgpu::ComputePipeline,
    compact: wgpu::ComputePipeline,
    cache: Option<Batch>,
    pub(super) force: bool,
}

pub(super) struct Batch {
    mesh: Weak<Mesh>,
    size: (u32, u32),
    // The groups reference the camera and immutable copies, but never the
    // depth texture. A target recreated at the same size is a new image.
    compact: wgpu::BindGroup,
    tiles: wgpu::Buffer,
    kept: wgpu::Buffer,
    commands: wgpu::Buffer,
    pub(super) triangles: wgpu::Buffer,
    groups: u32,
    counts: [u32; 2],
}

impl Culler {
    pub(super) fn new(device: &wgpu::Device) -> Option<Self> {
        let limits = device.limits();
        if !device.features().contains(features())
            || limits.max_storage_buffers_per_shader_stage < 6
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 32
            || limits.max_compute_workgroup_size_y < 8
        {
            return None;
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("3D occlusion"),
            source: wgpu::ShaderSource::Wgsl(include_str!("occlusion.wgsl").into()),
        });
        let pipeline = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let force = std::env::var("OPENARCHISTUDIO_GPU_OCCLUSION").is_ok_and(|v| v == "1");
        Some(Self { reduce: pipeline("reduce"), compact: pipeline("compact"), cache: None, force })
    }

    pub(super) fn retain(&mut self, mesh: &Arc<Mesh>) {
        if self.cache.as_ref().is_some_and(|b| !b.mesh.ptr_eq(&Arc::downgrade(mesh))) {
            self.clear();
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        globals: &wgpu::Buffer,
        up: &Uploaded,
        size: (u32, u32),
    ) -> bool {
        let mesh = &up.mesh;
        let [source] = up.instances.as_slice() else { return false };
        if !source.usage().contains(Usage::STORAGE) || up.shape_vertices.is_none() || mesh.shape_boxes.len() != mesh.shapes.len() {
            return false;
        }
        let key = Arc::downgrade(mesh);
        if self.cache.as_ref().is_some_and(|b| b.mesh.ptr_eq(&key) && b.size == size) {
            return true;
        }
        self.cache = None;
        let limits = device.limits();
        let limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        let tiles = u64::from(size.0.div_ceil(8)) * u64::from(size.1.div_ceil(8)) * 4;
        let mut counts = [0u32; 2];
        let mut groups = 0;
        for shape in &mesh.shapes {
            let n = shape.instances.len().div_ceil(32) as u32;
            groups += n;
            if shape.vertices.start < shape.clear_from {
                counts[0] += n;
            }
            if shape.clear_from < shape.vertices.end {
                counts[1] += n;
            }
        }
        let draws = counts[0] + counts[1];
        if groups == 0
            || draws == 0
            || groups > limits.max_compute_workgroups_per_dimension
            || (groups as u64 * 64).max(tiles).max(source.size()) > limit
            || source.size() != mesh.instances.len() as u64 * INSTANCE
        {
            return false;
        }
        let mut bytes = Vec::with_capacity(groups as usize * 64);
        let (mut solid, mut glass) = (0, counts[0]);
        for (index, (shape, &(lo, hi))) in mesh.shapes.iter().zip(&mesh.shape_boxes).enumerate() {
            let distant = up.distant.get(index).cloned().unwrap_or_default();
            let middle: [f32; 3] = std::array::from_fn(|i| ((hi[i] + lo[i]) * 0.5) as f32);
            let half: [f32; 3] = std::array::from_fn(|i| ((hi[i] - lo[i]) * 0.5) as f32);
            let (a, b, c) = (shape.vertices.start as u32, shape.clear_from as u32, shape.vertices.end as u32);
            for start in shape.instances.clone().step_by(32) {
                put(&mut bytes, &middle);
                put(&mut bytes, &[distant.len() as f32]);
                put(&mut bytes, &half);
                put_words(
                    &mut bytes,
                    &[0, start as u32, (shape.instances.end - start).min(32) as u32, solid, glass, a, b, c, distant.start],
                );
                solid += u32::from(a < b);
                glass += u32::from(b < c);
            }
        }
        let batches = Gpu::storage(device, bytes.len() as u64);
        queue.write_buffer(&batches, 0, &bytes);
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: Usage::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        let tiles = buffer("3D depth tiles", tiles, Usage::empty());
        let kept = buffer("3D visible instances", source.size(), Usage::VERTEX);
        let commands = buffer("3D draw commands", u64::from(draws) * 16, Usage::INDIRECT);
        let triangles = buffer("3D triangle count", 4, Usage::COPY_DST | Usage::COPY_SRC);
        let compact = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3D instance compaction"),
            layout: &self.compact.get_bind_group_layout(0),
            entries: &[
                entry(1, &tiles),
                entry(2, globals),
                entry(3, &batches),
                entry(4, source),
                entry(5, &kept),
                entry(6, &commands),
                entry(7, &triangles),
            ],
        });
        self.cache = Some(Batch { mesh: key, size, compact, tiles, kept, commands, triangles, groups, counts });
        true
    }

    pub(super) fn batch(&self) -> Option<&Batch> {
        self.cache.as_ref()
    }

    pub(super) fn clear(&mut self) {
        self.cache = None;
    }

    pub(super) fn encode(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, targets: &Targets) {
        let Some(batch) = &self.cache else { return };
        let reduce = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3D depth reduction"),
            layout: &self.reduce.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.depth) },
                entry(1, &batch.tiles),
            ],
        });
        encoder.clear_buffer(&batch.triangles, 0, None);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("3D occlusion"), timestamp_writes: None });
        pass.set_pipeline(&self.reduce);
        pass.set_bind_group(0, &reduce, &[]);
        pass.dispatch_workgroups(batch.size.0.div_ceil(64), batch.size.1.div_ceil(64), 1);
        pass.set_pipeline(&self.compact);
        pass.set_bind_group(0, &batch.compact, &[]);
        pass.dispatch_workgroups(batch.groups, 1, 1);
    }
}

impl Batch {
    pub(super) fn calls(&self) -> usize {
        self.counts.iter().filter(|&&n| n != 0).count()
    }

    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, clear: bool, shapes: &wgpu::Buffer) {
        let count = self.counts[usize::from(clear)];
        if count == 0 {
            return;
        }
        pass.set_vertex_buffer(0, shapes.slice(..));
        pass.set_vertex_buffer(1, self.kept.slice(..));
        let offset = if clear { u64::from(self.counts[0]) * 16 } else { 0 };
        pass.multi_draw_indirect(&self.commands, offset, count);
    }
}
