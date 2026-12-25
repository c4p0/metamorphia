//! Renders morphs with wgpu.
//!
//! The warps come from `metamorphia-core`; the GPU interpolates their lattices, samples the images
//! and blends. `metamorphia_core::render` is the reference for the result.
#![forbid(unsafe_code)]

use bytemuck::{Pod, Zeroable};
use metamorphia_core::{EdgeMode, Filter, Image, MorphWarps};
use wgpu::util::DeviceExt;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GpuError {
    #[error("a {0} x {1} image is too large for this GPU")]
    TooLarge(usize, usize),
    #[error("the GPU failed: {0}")]
    Failed(String),
}

/// A source image in GPU memory.
pub struct GpuImage {
    view: wgpu::TextureView,
    size: (usize, usize),
}

impl GpuImage {
    pub fn size(&self) -> (usize, usize) {
        self.size
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GpuParams {
    pub t_blend: f32,
    pub filter: Filter,
    pub edge: EdgeMode,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    size: [u32; 2],
    columns: u32,
    rows: u32,
    step: f32,
    blend: f32,
    bicubic: u32,
    transparent_outside: u32,
}

pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    linear: wgpu::ComputePipeline,
    screen: wgpu::ComputePipeline,
}

const LINEAR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const SCREEN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const PIXEL_BYTES: u32 = 16;

impl GpuRenderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let pipeline = |format: &str, encoding: &str| {
            let source = include_str!("morph.wgsl")
                .replace("OUTPUT_FORMAT, write", &format!("{format}, write"))
                .replace("OUTPUT_ENCODING(", &format!("{encoding}("));
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("morph"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            // Float textures can't be filtered on every GPU, and an inferred layout would ask for
            // it only if the shader did. It doesn't: it reads single pixels.
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("morph"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            linear: pipeline("rgba32float", "encode_linear"),
            screen: pipeline("rgba8unorm", "encode_screen"),
            device,
            queue,
        }
    }

    /// Runs `work` and returns the GPU's errors, such as running out of memory, which wgpu would
    /// otherwise turn into panics.
    fn guarded<T>(&self, work: impl FnOnce() -> Result<T, GpuError>) -> Result<T, GpuError> {
        use wgpu::ErrorFilter::{Internal, OutOfMemory, Validation};
        let scopes = [OutOfMemory, Validation, Internal].map(|filter| self.device.push_error_scope(filter));
        let result = work();
        // Scopes close in reverse order, all of them.
        let errors = scopes.into_iter().rev().filter_map(|scope| pollster::block_on(scope.pop()));
        match errors.collect::<Vec<_>>().first() {
            Some(error) => Err(GpuError::Failed(error.to_string())),
            None => result,
        }
    }

    fn check_size(&self, (w, h): (usize, usize)) -> Result<wgpu::Extent3d, GpuError> {
        let limits = self.device.limits();
        let bytes = w as u64 * h as u64 * u64::from(PIXEL_BYTES);
        if w.max(h) > limits.max_texture_dimension_2d as usize || bytes > limits.max_buffer_size {
            return Err(GpuError::TooLarge(w, h));
        }
        Ok(wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 })
    }

    fn texture(&self, size: wgpu::Extent3d, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("morph"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    pub fn upload(&self, image: &Image) -> Result<GpuImage, GpuError> {
        self.guarded(|| self.upload_unguarded(image))
    }

    fn upload_unguarded(&self, image: &Image) -> Result<GpuImage, GpuError> {
        let size = (image.width(), image.height());
        let extent = self.check_size(size)?;
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let texture = self.texture(extent, LINEAR, usage);
        self.queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(image.pixels()),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(extent.width * PIXEL_BYTES),
                rows_per_image: None,
            },
            extent,
        );
        // Writes keep their staging memory until the next submission.
        self.queue.submit([]);
        Ok(GpuImage { view: texture.create_view(&Default::default()), size })
    }

    /// Renders for display: 8-bit sRGB with alpha premultiplied after encoding. The work is
    /// submitted but may still be running when this returns.
    pub fn render_to_screen(
        &self,
        a: &GpuImage,
        b: &GpuImage,
        warps: &MorphWarps,
        params: GpuParams,
    ) -> Result<wgpu::Texture, GpuError> {
        self.guarded(|| {
            let extent = self.check_size(a.size)?;
            let usage = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING;
            let output = self.texture(extent, SCREEN, usage);
            self.queue.submit([self.encode(&self.screen, a, b, warps, params, &output).finish()]);
            Ok(output)
        })
    }

    /// Renders and reads the result back.
    pub fn render(&self, a: &GpuImage, b: &GpuImage, warps: &MorphWarps, params: GpuParams) -> Result<Image, GpuError> {
        self.guarded(|| self.render_unguarded(a, b, warps, params))
    }

    fn render_unguarded(
        &self,
        a: &GpuImage,
        b: &GpuImage,
        warps: &MorphWarps,
        params: GpuParams,
    ) -> Result<Image, GpuError> {
        let extent = self.check_size(a.size)?;
        let stride = (extent.width * PIXEL_BYTES).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(stride) * u64::from(extent.height);
        if bytes > self.device.limits().max_buffer_size {
            return Err(GpuError::TooLarge(a.size.0, a.size.1));
        }
        let usage = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let output = self.texture(extent, LINEAR, usage);
        let mut encoder = self.encode(&self.linear, a, b, warps, params, &output);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("morph readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            extent,
        );
        self.queue.submit([encoder.finish()]);

        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let lost = |e: &dyn std::fmt::Display| GpuError::Failed(e.to_string());
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| lost(&e))?;
        receiver.recv().map_err(|e| lost(&e))?.map_err(|e| lost(&e))?;
        let data = buffer.slice(..).get_mapped_range().map_err(|e| lost(&e))?;
        let row = (extent.width * PIXEL_BYTES) as usize;
        let mut pixels: Vec<[f32; 4]> = Vec::with_capacity(a.size.0 * a.size.1);
        for line in data.chunks_exact(stride as usize) {
            pixels.extend_from_slice(bytemuck::cast_slice(&line[..row]));
        }
        Image::new(a.size.0, a.size.1, pixels).ok_or(GpuError::TooLarge(a.size.0, a.size.1))
    }

    fn encode(
        &self,
        pipeline: &wgpu::ComputePipeline,
        a: &GpuImage,
        b: &GpuImage,
        warps: &MorphWarps,
        params: GpuParams,
        output: &wgpu::Texture,
    ) -> wgpu::CommandEncoder {
        let lattices = warps.lattices();
        let (columns, rows) = lattices[0].size();
        let uniforms = Uniforms {
            size: [output.width(), output.height()],
            columns: columns as u32,
            rows: rows as u32,
            step: lattices[0].step() as f32,
            blend: params.t_blend,
            bicubic: u32::from(params.filter == Filter::Bicubic),
            transparent_outside: u32::from(params.edge == EdgeMode::Transparent),
        };
        let buffer = |contents: &[u8], usage| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("morph"), contents, usage })
        };
        let uniforms = buffer(bytemuck::bytes_of(&uniforms), wgpu::BufferUsages::UNIFORM);
        let nodes = lattices.map(|lattice| {
            let nodes: Vec<[f32; 2]> = lattice.nodes().iter().map(|p| [p.x as f32, p.y as f32]).collect();
            buffer(bytemuck::cast_slice(&nodes), wgpu::BufferUsages::STORAGE)
        });
        let output = output.create_view(&Default::default());
        let entries = [
            uniforms.as_entire_binding(),
            wgpu::BindingResource::TextureView(&a.view),
            wgpu::BindingResource::TextureView(&b.view),
            nodes[0].as_entire_binding(),
            nodes[1].as_entire_binding(),
            wgpu::BindingResource::TextureView(&output),
        ];
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("morph"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &(0..)
                .zip(entries)
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect::<Vec<_>>(),
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(workgroups(a.size.0), workgroups(a.size.1), 1);
        drop(pass);
        encoder
    }
}

/// Workgroups of 8 pixels that cover a side.
fn workgroups(pixels: usize) -> u32 {
    pixels.div_ceil(8) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_errors_are_returned() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else { return };
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let gpu = GpuRenderer::new(device, queue);
        // wgpu panics on an empty texture if nobody asks for its errors.
        let empty = wgpu::Extent3d { width: 0, height: 1, depth_or_array_layers: 1 };
        let result = gpu.guarded(|| Ok(gpu.texture(empty, LINEAR, wgpu::TextureUsages::COPY_DST)));
        assert!(matches!(result, Err(GpuError::Failed(_))));
        assert_eq!(gpu.guarded(|| Ok(1)), Ok(1));
    }
}
