use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use wgpu::{
    Adapter, AdapterInfo, Backend, Backends, BindGroup, BindGroupDescriptor, BindGroupEntry,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType,
    BufferDescriptor, BufferUsages, CommandEncoder, ComputePassDescriptor, ComputePipeline,
    ComputePipelineDescriptor, Device, DeviceDescriptor, DeviceType, Instance, InstanceDescriptor,
    MapMode, PipelineLayoutDescriptor, PollType, Queue, ShaderModuleDescriptor, ShaderSource,
    ShaderStages,
};

use crate::{Block, DEVICE_FAILURE, INVALID_CONNECTIVITY, MAX_LEN, THREADS};

#[derive(Clone, Copy)]
pub(super) enum AdapterPolicy {
    Hardware,
    #[cfg(test)]
    Lavapipe,
}

impl AdapterPolicy {
    pub(super) fn allows(self, info: &AdapterInfo) -> bool {
        if info.backend != Backend::Vulkan {
            return false;
        }
        match self {
            Self::Hardware => {
                matches!(
                    info.device_type,
                    DeviceType::DiscreteGpu | DeviceType::IntegratedGpu
                )
            }
            #[cfg(test)]
            Self::Lavapipe => {
                info.device_type == DeviceType::Cpu
                    && (info.name.contains("llvmpipe") || info.driver.contains("lavapipe"))
            }
        }
    }
}

pub(super) struct Gpu {
    device: Device,
    queue: Queue,
    failed: Arc<AtomicBool>,
    params: Buffer,
    input: Buffer,
    output: Buffer,
    invalid: Buffer,
    readback: Buffer,
    bindings: BindGroup,
    encode: ComputePipeline,
    unshuffle: ComputePipeline,
    scan_tiles: ComputePipeline,
    prefix_tiles: ComputePipeline,
    finish_decode: ComputePipeline,
}

impl Gpu {
    pub(super) fn open(policy: AdapterPolicy) -> Option<Self> {
        let instance = Instance::new(&InstanceDescriptor {
            backends: Backends::VULKAN,
            ..Default::default()
        });
        let mut adapters = instance.enumerate_adapters(Backends::VULKAN);
        adapters.sort_by_key(|adapter| adapter.get_info().device_type != DeviceType::DiscreteGpu);
        adapters
            .iter()
            .filter(|adapter| policy.allows(&adapter.get_info()))
            .find_map(Self::from_adapter)
    }

    fn from_adapter(adapter: &Adapter) -> Option<Self> {
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("Talos UGRID Vulkan"),
            ..Default::default()
        }))
        .ok()?;
        let failed = Arc::new(AtomicBool::new(false));
        let device_error = failed.clone();
        device.on_uncaptured_error(Arc::new(move |_| {
            device_error.store(true, Ordering::Release)
        }));
        let device_lost = failed.clone();
        device.set_device_lost_callback(move |_, _| device_lost.store(true, Ordering::Release));

        let len = u64::from(MAX_LEN);
        let buffer = |label, size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = buffer("params", 20, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        let input = buffer("input", len, BufferUsages::STORAGE | BufferUsages::COPY_DST);
        let output = buffer(
            "output",
            len,
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let invalid = buffer(
            "invalid connectivity",
            4,
            BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
        );
        let tiles = buffer(
            "tile prefixes",
            len / u64::from(THREADS) + 8 * 4,
            BufferUsages::STORAGE,
        );
        let readback = buffer(
            "readback",
            len + 4,
            BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        );

        let types = [
            BufferBindingType::Uniform,
            BufferBindingType::Storage { read_only: true },
            BufferBindingType::Storage { read_only: false },
            BufferBindingType::Storage { read_only: false },
            BufferBindingType::Storage { read_only: false },
        ];
        let layout_entries = types.map(|ty| BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        });
        let entries: [_; 5] = std::array::from_fn(|i| BindGroupLayoutEntry {
            binding: i as u32,
            visibility: ShaderStages::COMPUTE,
            ty: layout_entries[i],
            count: None,
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        });
        let buffers = [&params, &input, &output, &invalid, &tiles];
        let entries: [_; 5] = std::array::from_fn(|i| BindGroupEntry {
            binding: i as u32,
            resource: buffers[i].as_entire_binding(),
        });
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("UGRID v1"),
            source: ShaderSource::Wgsl(include_str!("ugrid.wgsl").into()),
        });
        let pipeline = |entry_point| {
            device.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let encode = pipeline("encode");
        let unshuffle = pipeline("unshuffle");
        let scan_tiles = pipeline("scan_tiles");
        let prefix_tiles = pipeline("prefix_tiles");
        let finish_decode = pipeline("finish_decode");
        if failed.load(Ordering::Acquire) {
            return None;
        }
        Some(Self {
            device,
            queue,
            failed,
            params,
            input,
            output,
            invalid,
            readback,
            bindings,
            encode,
            unshuffle,
            scan_tiles,
            prefix_tiles,
            finish_decode,
        })
    }

    pub(super) fn transform(&mut self, block: &Block, input: &[u8]) -> Result<Vec<u8>, i32> {
        if self.failed.load(Ordering::Acquire) {
            return Err(DEVICE_FAILURE);
        }
        let rows = block.len / block.width;
        let cols = block.width / 4;
        let params = [rows, cols, block.kind, block.big_endian, block.points].map(u32::to_le);
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        self.queue.write_buffer(&self.input, 0, input);

        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&self.invalid, 0, None);
        let word_groups = (block.len / 4).div_ceil(THREADS);
        if block.decode == 0 {
            self.dispatch(&mut encoder, &self.encode, word_groups, 1);
        } else if block.kind == 0 {
            self.dispatch(&mut encoder, &self.unshuffle, word_groups, 1);
        } else {
            self.dispatch(&mut encoder, &self.scan_tiles, rows.div_ceil(THREADS), cols);
            self.dispatch(&mut encoder, &self.prefix_tiles, cols, 1);
            self.dispatch(&mut encoder, &self.finish_decode, word_groups, 1);
        }
        let len = u64::from(block.len);
        encoder.copy_buffer_to_buffer(&self.output, 0, &self.readback, 0, len);
        encoder.copy_buffer_to_buffer(&self.invalid, 0, &self.readback, len, 4);
        let submission = self.queue.submit([encoder.finish()]);

        let slice = self.readback.slice(..len + 4);
        let (send, recv) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |status| {
            let _ = send.send(status);
        });
        let polled = self.device.poll(PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(30)),
        });
        if polled.is_err() || !matches!(recv.try_recv(), Ok(Ok(()))) {
            self.failed.store(true, Ordering::Release);
            return Err(DEVICE_FAILURE);
        }

        let mut bytes = Vec::new();
        let status = {
            let mapped = slice.get_mapped_range();
            let (transformed, invalid) = mapped.split_at(input.len());
            if invalid != [0; 4] {
                Err(INVALID_CONNECTIVITY)
            } else {
                bytes
                    .try_reserve_exact(transformed.len())
                    .map_err(|_| DEVICE_FAILURE)
                    .map(|()| {
                        bytes.extend_from_slice(transformed);
                    })
            }
        };
        self.readback.unmap();
        if self.failed.load(Ordering::Acquire) {
            return Err(DEVICE_FAILURE);
        }
        status.map(|()| bytes)
    }

    fn dispatch(&self, encoder: &mut CommandEncoder, pipeline: &ComputePipeline, x: u32, y: u32) {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.dispatch_workgroups(x, y, 1);
    }
}
