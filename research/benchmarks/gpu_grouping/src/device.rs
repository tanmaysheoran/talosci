use std::time::Instant;

use serde::Serialize;
use talos_core::mesh::stl::BinaryStl;
use wgpu::util::DeviceExt;
use wgpu::{Buffer, BufferUsages as Usage, ComputePipeline, Device, Features};

const PASSES: usize = 12;
const TIMESTAMPS: u64 = 5 * 8;

pub struct Gpu {
    pub info: wgpu::AdapterInfo,
    pub device: Device,
    pub queue: wgpu::Queue,
    pub layout: wgpu::BindGroupLayout,
    canonical: ComputePipeline,
    pub histogram: ComputePipeline,
    pub scan: ComputePipeline,
    pub scatter: ComputePipeline,
}

impl Gpu {
    pub fn open(software: bool) -> Self {
        Self::try_open(software).expect("No matching Vulkan device with subgroups and timestamps")
    }

    pub fn try_open(software: bool) -> Option<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..Default::default()
        });
        let required = Features::SUBGROUP
            | Features::TIMESTAMP_QUERY
            | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let adapter = instance
            .enumerate_adapters(wgpu::Backends::VULKAN)
            .into_iter()
            .find(|a| {
                let kind = a.get_info().device_type;
                let allowed = if software {
                    kind == wgpu::DeviceType::Cpu
                } else {
                    matches!(
                        kind,
                        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
                    )
                };
                allowed && a.features().contains(required)
            })?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: required,
            ..Default::default()
        }))
        .ok()?;
        let shader = device.create_shader_module(wgpu::include_wgsl!("group.wgsl"));
        let entries = std::array::from_fn::<_, 7, _>(|i| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: if i == 6 {
                    wgpu::BufferBindingType::Uniform
                } else {
                    wgpu::BufferBindingType::Storage { read_only: i == 0 }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Some(Self {
            info: adapter.get_info(),
            canonical: pipeline("canonical"),
            histogram: pipeline("histogram"),
            scan: pipeline("scan"),
            scatter: pipeline("scatter"),
            layout,
            device,
            queue,
        })
    }
}

#[derive(Serialize)]
pub struct Transfer {
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub host_stage_ms: f64,
    pub host_copy_ms: f64,
    pub upload_ms: f64,
    pub keys_ms: f64,
    pub radix_ms: f64,
    pub readback_ms: f64,
}

pub struct Batch<'a> {
    gpu: &'a Gpu,
    mesh: &'a BinaryStl,
    groups: u32,
    bindings: Vec<wgpu::BindGroup>,
    input: Buffer,
    upload: Buffer,
    keys: Buffer,
    ids: Buffer,
    readback: Buffer,
    queries: wgpu::QuerySet,
    resolved: Buffer,
    uploaded: bool,
}

impl<'a> Batch<'a> {
    pub fn new(gpu: &'a Gpu, mesh: &'a BinaryStl) -> Self {
        let n = mesh.triangle_count() as u64;
        let device = &gpu.device;
        let limits = device.limits();
        assert!(n > 0 && n < 1 << 30);
        assert!(36 * n <= u64::from(limits.max_storage_buffer_binding_size));
        assert!(40 * n + TIMESTAMPS <= limits.max_buffer_size);
        let groups = n.div_ceil(256) as u32;
        assert!(groups <= limits.max_compute_workgroups_per_dimension);
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: usage.contains(Usage::MAP_WRITE),
            })
        };
        let upload = buffer(36 * n, Usage::MAP_WRITE | Usage::COPY_SRC);
        let input = buffer(36 * n, Usage::STORAGE | Usage::COPY_DST);
        let keys = buffer(36 * n, Usage::STORAGE | Usage::COPY_SRC);
        let ids = buffer(4 * n, Usage::STORAGE | Usage::COPY_SRC);
        let temp = buffer(4 * n, Usage::STORAGE);
        let ranks = buffer(4 * n, Usage::STORAGE);
        let offsets = buffer(64 * (u64::from(groups) + 1), Usage::STORAGE);
        let bindings = (0..PASSES)
            .map(|p| {
                let shift = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    usage: Usage::UNIFORM,
                    contents: &(48 + 4 * p as u32).to_le_bytes(),
                });
                let (src, dst) = if p % 2 == 0 {
                    (&ids, &temp)
                } else {
                    (&temp, &ids)
                };
                let buffers = [&input, &keys, src, dst, &offsets, &ranks, &shift];
                let entries = std::array::from_fn::<_, 7, _>(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: buffers[i].as_entire_binding(),
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &gpu.layout,
                    entries: &entries,
                })
            })
            .collect();
        Self {
            gpu,
            mesh,
            groups,
            bindings,
            input,
            upload,
            keys,
            ids,
            readback: buffer(TIMESTAMPS + 40 * n, Usage::COPY_DST | Usage::MAP_READ),
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: None,
                ty: wgpu::QueryType::Timestamp,
                count: 5,
            }),
            resolved: buffer(TIMESTAMPS, Usage::QUERY_RESOLVE | Usage::COPY_SRC),
            uploaded: false,
        }
    }

    pub fn replace_input(&mut self, mesh: &'a BinaryStl) {
        assert_eq!(self.mesh.triangle_count(), mesh.triangle_count());
        self.mesh = mesh;
        self.uploaded = false;
    }

    pub fn execute(&mut self, full: bool, resident: bool) -> (Vec<u32>, Transfer) {
        let gpu = self.gpu;
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        let start = Instant::now();
        cmd.write_timestamp(&self.queries, 0);
        if resident {
            assert!(self.uploaded);
        } else {
            self.upload
                .slice(..)
                .get_mapped_range_mut()
                .copy_from_slice(bytemuck::cast_slice(&self.mesh.vertices));
            self.upload.unmap();
            cmd.copy_buffer_to_buffer(&self.upload, 0, &self.input, 0, self.input.size());
            self.uploaded = true;
        }
        let host_stage_ms = start.elapsed().as_secs_f64() * 1e3;
        cmd.write_timestamp(&self.queries, 1);
        {
            let mut pass = cmd.begin_compute_pass(&Default::default());
            pass.set_pipeline(&gpu.canonical);
            pass.set_bind_group(0, &self.bindings[0], &[]);
            pass.dispatch_workgroups(self.groups, 1, 1);
        }
        cmd.write_timestamp(&self.queries, 2);
        {
            let mut pass = cmd.begin_compute_pass(&Default::default());
            for bindings in &self.bindings {
                pass.set_bind_group(0, bindings, &[]);
                for (pipeline, count) in [
                    (&gpu.histogram, self.groups),
                    (&gpu.scan, 16),
                    (&gpu.scatter, self.groups),
                ] {
                    pass.set_pipeline(pipeline);
                    pass.dispatch_workgroups(count, 1, 1);
                }
            }
        }
        cmd.write_timestamp(&self.queries, 3);
        cmd.copy_buffer_to_buffer(&self.ids, 0, &self.readback, TIMESTAMPS, self.ids.size());
        let mut end = TIMESTAMPS + self.ids.size();
        if full {
            cmd.copy_buffer_to_buffer(&self.keys, 0, &self.readback, end, self.keys.size());
            end += self.keys.size();
        }
        cmd.write_timestamp(&self.queries, 4);
        cmd.resolve_query_set(&self.queries, 0..5, &self.resolved, 0);
        cmd.copy_buffer_to_buffer(&self.resolved, 0, &self.readback, 0, TIMESTAMPS);
        gpu.queue.submit([cmd.finish()]);
        let slice = self.readback.slice(..end);
        slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
        if !resident {
            self.upload
                .slice(..)
                .map_async(wgpu::MapMode::Write, |result| result.unwrap());
        }
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let start = Instant::now();
        let data = slice.get_mapped_range();
        let (times, payload) = data.split_at(TIMESTAMPS as usize);
        let stamps: [u64; 5] = bytemuck::pod_read_unaligned(times);
        let words = bytemuck::cast_slice(payload).to_vec();
        drop(data);
        self.readback.unmap();
        let host_copy_ms = start.elapsed().as_secs_f64() * 1e3;
        let delta = |i: usize| {
            (stamps[i + 1] - stamps[i]) as f64 * f64::from(gpu.queue.get_timestamp_period()) / 1e6
        };
        let report = Transfer {
            up_bytes: if resident { 0 } else { self.input.size() },
            down_bytes: end - TIMESTAMPS,
            host_stage_ms,
            host_copy_ms,
            upload_ms: delta(0),
            keys_ms: delta(1),
            radix_ms: delta(2),
            readback_ms: delta(3),
        };
        (words, report)
    }
}
