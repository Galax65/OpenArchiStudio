//! Timestamp queries for the window's benchmark only. Never wait for the GPU:
//! an occupied ring drops a sample, not a frame. At most 36 bytes cross per sample.
use super::wgpu;
use std::sync::{Arc, Mutex};

pub(super) fn features() -> wgpu::Features {
    wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
}

#[derive(Default)]
pub(crate) struct Sample {
    pub step: usize,
    pub visible_ms: f64,
    pub prepared_ms: f64,
    pub encoded_ms: f64,
    pub pre_ms: f64,
    pub surfaces_ms: f64,
    pub post_ms: f64,
    pub triangles: usize,
    pub draws: usize,
    pub groups: usize,
    pub copies: usize,
    pub indirect: bool,
}

pub(super) fn elapsed(started: Option<std::time::Instant>) -> f64 {
    started.map_or(0., |t| t.elapsed().as_secs_f64() * 1000.)
}

#[derive(Default)]
struct Ring {
    free: Vec<wgpu::Buffer>,
    ready: Vec<Sample>,
}

pub(crate) struct Clock {
    ticks: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    ring: Arc<Mutex<Ring>>,
    ms: f64,
    pub(super) step: usize,
}

pub(super) fn stamp(clock: &Option<Clock>, encoder: &mut wgpu::CommandEncoder, i: u32) {
    if let Some(clock) = clock {
        encoder.write_timestamp(&clock.ticks, i);
    }
}

impl Clock {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        use wgpu::BufferUsages as U;
        let ticks = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("3D frame timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 4,
        });
        let buffer =
            |usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some("3D timer"), size: 32, usage, mapped_at_creation: false });
        let resolved = buffer(U::QUERY_RESOLVE | U::COPY_SRC);
        let free = (0..6)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("3D sample"),
                    size: 36,
                    usage: U::COPY_DST | U::MAP_READ,
                    mapped_at_creation: false,
                })
            })
            .collect();
        Self {
            ticks,
            resolved,
            ring: Arc::new(Mutex::new(Ring { free, ..Default::default() })),
            ms: f64::from(queue.get_timestamp_period()) * 1e-6,
            step: 0,
        }
    }

    pub(super) fn collect(&self, out: &mut Vec<Sample>) {
        if let Ok(mut ring) = self.ring.lock() {
            out.append(&mut ring.ready);
        }
    }

    pub(super) fn finish(&self, encoder: &mut wgpu::CommandEncoder, count: Option<&wgpu::Buffer>, mut sample: Sample) {
        let Some(buffer) = self.ring.lock().ok().and_then(|mut ring| ring.free.pop()) else { return };
        encoder.write_timestamp(&self.ticks, 3);
        encoder.resolve_query_set(&self.ticks, 0..4, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &buffer, 0, 32);
        if let Some(count) = count {
            encoder.copy_buffer_to_buffer(count, 0, &buffer, 32, 4);
            sample.indirect = true;
        }
        let (ms, ring, read) = (self.ms, Arc::clone(&self.ring), buffer.clone());
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |result| {
            let ticks = if result.is_ok() {
                let ticks = read.slice(..).get_mapped_range().ok().map(|bytes| {
                    if sample.indirect {
                        sample.triangles += bytemuck::pod_read_unaligned::<u32>(&bytes[32..]) as usize;
                    }
                    bytemuck::pod_read_unaligned::<[u64; 4]>(&bytes[..32])
                });
                read.unmap();
                ticks
            } else {
                None
            };
            if let Ok(mut slots) = ring.lock() {
                slots.free.push(read);
                if let Some([a, b, c, d]) = ticks
                    && a <= b
                    && b <= c
                    && c <= d
                    && a < d
                {
                    sample.pre_ms = (b - a) as f64 * ms;
                    sample.surfaces_ms = (c - b) as f64 * ms;
                    sample.post_ms = (d - c) as f64 * ms;
                    slots.ready.push(sample);
                }
            }
        });
    }
}
