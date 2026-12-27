use talos_core::mesh::stl::BinaryStl;
use wgpu::util::DeviceExt;
use wgpu::{Buffer, BufferUsages as Usage, CommandEncoder, ComputePipeline};

use crate::device::Gpu;
use crate::ranked::Ranks;

pub struct Vulkan {
    pub gpu: Gpu,
    weld: ComputePipeline,
    invert: ComputePipeline,
    rotate: ComputePipeline,
    gather: ComputePipeline,
    shifts: Vec<Buffer>,
}

impl Vulkan {
    pub fn open(software: bool) -> Self {
        Self::try_open(software).expect("No suitable Vulkan device for ranking")
    }

    pub fn try_open(software: bool) -> Option<Self> {
        let gpu = Gpu::try_open(software)?;
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("group.wgsl"), "\n", include_str!("rank.wgsl")).into(),
            ),
        });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                layout: None,
                module: &shader,
                label: Some(entry),
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let shifts = (256u32..352)
            .chain(512..576)
            .step_by(4)
            .map(|shift| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    usage: Usage::UNIFORM,
                    contents: &shift.to_le_bytes(),
                })
            })
            .collect();
        Some(Self {
            weld: pipeline("weld"),
            invert: pipeline("invert"),
            rotate: pipeline("rotate_faces"),
            gather: pipeline("gather_faces"),
            gpu,
            shifts,
        })
    }

    fn buffer(&self, size: u64, usage: Usage) -> Buffer {
        self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    fn dispatch(
        &self,
        cmd: &mut CommandEncoder,
        pipeline: &ComputePipeline,
        buffers: &[(u32, &Buffer)],
        n: u64,
    ) {
        let entries: Vec<_> = buffers
            .iter()
            .map(|&(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        let bindings = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
                label: None,
            });
        let mut pass = cmd.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(n.div_ceil(256) as u32, 1, 1);
    }

    fn sort(
        &self,
        cmd: &mut CommandEncoder,
        input: &Buffer,
        keys: &Buffer,
        ids: &Buffer,
        faces: bool,
    ) {
        let groups = (ids.size() / 4).div_ceil(256);
        let scratch = self.buffer(ids.size(), Usage::STORAGE);
        let ranks = self.buffer(ids.size(), Usage::STORAGE);
        let offsets = self.buffer(64 * (groups + 1), Usage::STORAGE);
        let digits = if faces {
            &self.shifts[24..]
        } else {
            &self.shifts[..24]
        };
        let mut pass = cmd.begin_compute_pass(&Default::default());
        for (p, shift) in digits.iter().enumerate() {
            let (a, b) = if p % 2 == 0 {
                (ids, &scratch)
            } else {
                (&scratch, ids)
            };
            let buffers = [input, keys, a, b, &offsets, &ranks, shift];
            let entries = std::array::from_fn::<_, 7, _>(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: buffers[i].as_entire_binding(),
            });
            let group = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    layout: &self.gpu.layout,
                    entries: &entries,
                    label: None,
                });
            pass.set_bind_group(0, &group, &[]);
            for (pipeline, count) in [
                (&self.gpu.histogram, groups),
                (&self.gpu.scan, 16),
                (&self.gpu.scatter, groups),
            ] {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(count as u32, 1, 1);
            }
        }
    }

    fn submit(&self, cmd: CommandEncoder, staging: &Buffer) -> Option<()> {
        let submission = self.gpu.queue.submit([cmd.finish()]);
        let (send, recv) = std::sync::mpsc::channel();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |status| {
                let _ = send.send(status);
            });
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(60)),
            })
            .ok()?;
        recv.try_recv().ok()?.ok()
    }

    pub fn compute(&self, mesh: &BinaryStl) -> (Ranks, [f32; 4]) {
        self.rank(&mesh.vertices)
            .expect("Unsupported vertex or triangle count")
    }

    pub fn rank(&self, triangles: &[[[u32; 3]; 3]]) -> Option<(Ranks, [f32; 4])> {
        let n = triangles.len() as u64;
        let device = &self.gpu.device;
        let limit = u64::from(device.limits().max_storage_buffer_binding_size);
        if !(1..=4_000_000).contains(&n)
            || 36 * n > limit
            || 4 * ((6 * n).next_power_of_two() + 1) > limit
        {
            return None;
        }
        let upload = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            usage: Usage::COPY_SRC,
            contents: bytemuck::cast_slice(triangles),
        });
        let verts = self.buffer(36 * n, Usage::STORAGE | Usage::COPY_DST);
        let keys = self.buffer(36 * n, Usage::STORAGE | Usage::COPY_SRC);
        let slots = self.buffer(12 * n, Usage::STORAGE);
        let owners = self.buffer(12 * n, Usage::STORAGE);
        let initial = self.buffer(12 * n, Usage::STORAGE | Usage::COPY_SRC);
        let table = self.buffer(
            4 * ((6 * n).next_power_of_two() + 1),
            Usage::STORAGE | Usage::COPY_SRC,
        );
        let counter = self.buffer(4, Usage::MAP_READ | Usage::COPY_DST);
        let times = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: None,
            ty: wgpu::QueryType::Timestamp,
            count: 6,
        });
        let mut cmd = device.create_command_encoder(&Default::default());
        cmd.write_timestamp(&times, 0);
        cmd.copy_buffer_to_buffer(&upload, 0, &verts, 0, verts.size());
        cmd.write_timestamp(&times, 1);
        self.dispatch(
            &mut cmd,
            &self.weld,
            &[
                (0, &verts),
                (1, &keys),
                (2, &initial),
                (3, &owners),
                (5, &slots),
                (7, &table),
            ],
            3 * n,
        );
        cmd.copy_buffer_to_buffer(&table, 0, &counter, 0, 4);
        cmd.write_timestamp(&times, 2);
        self.submit(cmd, &counter)?;
        let count = u64::from(bytemuck::pod_read_unaligned::<u32>(
            &counter.slice(..).get_mapped_range(),
        ));
        counter.unmap();
        if !(1..=(3 * n).min(1 << 21)).contains(&count) {
            return None;
        }
        let ids = self.buffer(4 * count, Usage::STORAGE | Usage::COPY_DST);
        let inverse = self.buffer(12 * n, Usage::STORAGE);
        let face_keys = self.buffer(8 * n, Usage::STORAGE);
        let faces = self.buffer(4 * n, Usage::STORAGE | Usage::COPY_SRC);
        let ordered = self.buffer(8 * n, Usage::STORAGE | Usage::COPY_SRC);
        let output = self.buffer(12 * (n + count) + 48, Usage::COPY_DST | Usage::MAP_READ);
        let resolved = self.buffer(48, Usage::QUERY_RESOLVE | Usage::COPY_SRC);
        let mut cmd = device.create_command_encoder(&Default::default());
        cmd.copy_buffer_to_buffer(&initial, 0, &ids, 0, ids.size());
        self.sort(&mut cmd, &verts, &keys, &ids, false);
        self.dispatch(
            &mut cmd,
            &self.invert,
            &[
                (0, &verts),
                (1, &keys),
                (2, &ids),
                (3, &inverse),
                (5, &slots),
            ],
            count,
        );
        cmd.write_timestamp(&times, 3);
        self.dispatch(
            &mut cmd,
            &self.rotate,
            &[(1, &face_keys), (2, &faces), (3, &owners), (5, &inverse)],
            n,
        );
        self.sort(&mut cmd, &verts, &face_keys, &faces, true);
        self.dispatch(
            &mut cmd,
            &self.gather,
            &[(1, &face_keys), (2, &faces), (3, &ordered)],
            n,
        );
        cmd.write_timestamp(&times, 4);
        cmd.copy_buffer_to_buffer(&ordered, 0, &output, 48, 8 * n);
        cmd.copy_buffer_to_buffer(&faces, 0, &output, 48 + 8 * n, 4 * n);
        cmd.copy_buffer_to_buffer(&keys, 0, &output, 48 + 12 * n, 12 * count);
        cmd.write_timestamp(&times, 5);
        cmd.resolve_query_set(&times, 0..6, &resolved, 0);
        cmd.copy_buffer_to_buffer(&resolved, 0, &output, 0, 48);
        self.submit(cmd, &output)?;
        let data = output.slice(..).get_mapped_range();
        let (stamp, raw) = data.split_at(48);
        let stamp: [u64; 6] = bytemuck::pod_read_unaligned(stamp);
        let (a, rest) = raw.split_at(8 * n as usize);
        let (b, c) = rest.split_at(4 * n as usize);
        let ranks = Ranks {
            keys: bytemuck::cast_slice(a).to_vec(),
            ids: bytemuck::cast_slice(b).to_vec(),
            vertices: bytemuck::cast_slice(c).to_vec(),
        };
        drop(data);
        output.unmap();
        let ms = |a: usize, b: usize| {
            stamp[b].wrapping_sub(stamp[a]) as f32 * self.gpu.queue.get_timestamp_period() / 1e6
        };
        Some((ranks, [ms(0, 1), ms(1, 3), ms(3, 4), ms(4, 5)]))
    }
}
