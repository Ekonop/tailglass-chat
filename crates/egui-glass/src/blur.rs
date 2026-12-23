//! Optional `wgpu` frosted-glass blur shader and `egui_wgpu` paint callback.

use std::borrow::Cow;

use egui::PaintCallbackInfo;
use egui_wgpu::{Callback, CallbackResources, CallbackTrait, ScreenDescriptor};
use wgpu::util::DeviceExt as _;

/// Embedded WGSL source for the frosted-glass blur and specular-rim shader.
pub const SHADER_WGSL: &str = include_str!("blur.wgsl");

/// Returns `true` because the `blur` feature is enabled.
pub fn blur_available() -> bool {
    true
}

/// GPU uniform payload matching `GlassUniforms` in `blur.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GlassBlurUniforms {
    /// Target surface size in physical pixels.
    pub rect_size: [f32; 2],
    /// Corner radius in physical pixels.
    pub corner_radius: f32,
    /// Blur sample spread in pixels.
    pub blur_radius: f32,
    /// Glass tint color (`rgba` in `[0.0, 1.0]`).
    pub tint_color: [f32; 4],
    /// Peak intensity of the top specular rim highlight.
    pub specular_alpha: f32,
    /// Chromatic edge dispersion offset in pixels.
    pub chromatic_offset: f32,
    /// 16-byte alignment padding.
    pub _pad: [f32; 2],
}

impl Default for GlassBlurUniforms {
    fn default() -> Self {
        Self {
            rect_size: [256.0, 256.0],
            corner_radius: 14.0,
            blur_radius: 6.0,
            tint_color: [0.071, 0.078, 0.098, 0.84],
            specular_alpha: 0.10,
            chromatic_offset: 1.5,
            _pad: [0.0; 2],
        }
    }
}

impl GlassBlurUniforms {
    /// Creates uniforms for a panel of `rect_size`, `corner_radius`, and `blur_radius`.
    pub fn new(rect_size: [f32; 2], corner_radius: f32, blur_radius: f32) -> Self {
        Self {
            rect_size,
            corner_radius,
            blur_radius,
            ..Self::default()
        }
    }
}

/// Cached `wgpu` pipeline and bindings stored inside `egui_wgpu::CallbackResources`.
struct GlassBlurResources {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl GlassBlurResources {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("egui_glass_blur_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER_WGSL)),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui_glass_blur_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("egui_glass_blur_uniforms"),
            contents: bytemuck::bytes_of(&GlassBlurUniforms::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        // 1x1 dark fallback backdrop texture until a live backdrop texture is supplied.
        let fallback_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("egui_glass_fallback_backdrop"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &fallback_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[12, 13, 16, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let fallback_view = fallback_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("egui_glass_blur_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui_glass_blur_bg"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&fallback_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("egui_glass_blur_pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("egui_glass_blur_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            uniform_buffer,
            bind_group,
        }
    }
}

/// `egui_wgpu` paint callback rendering the frosted-glass blur shader inside a panel rect.
#[derive(Clone, Debug)]
pub struct GlassBlurCallback {
    /// Uniform parameters uploaded before the render pass executes.
    pub uniforms: GlassBlurUniforms,
    /// Swapchain / target surface format used when lazily creating the render pipeline.
    pub target_format: wgpu::TextureFormat,
}

impl GlassBlurCallback {
    /// Creates a new [`GlassBlurCallback`] for the given uniforms and target surface format.
    pub fn new(uniforms: GlassBlurUniforms, target_format: wgpu::TextureFormat) -> Self {
        Self {
            uniforms,
            target_format,
        }
    }

    /// Wraps this callback into an [`egui::PaintCallback`] covering `rect`.
    pub fn paint_callback(
        rect: egui::Rect,
        uniforms: GlassBlurUniforms,
        target_format: wgpu::TextureFormat,
    ) -> egui::PaintCallback {
        Callback::new_paint_callback(rect, Self::new(uniforms, target_format))
    }
}

impl CallbackTrait for GlassBlurCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let res = callback_resources
            .entry::<GlassBlurResources>()
            .or_insert_with(|| GlassBlurResources::new(device, queue, self.target_format));
        queue.write_buffer(&res.uniform_buffer, 0, bytemuck::bytes_of(&self.uniforms));
        Vec::new()
    }

    fn paint(
        &self,
        _info: PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        if let Some(res) = callback_resources.get::<GlassBlurResources>() {
            render_pass.set_pipeline(&res.pipeline);
            render_pass.set_bind_group(0, &res.bind_group, &[]);
            render_pass.draw(0..6, 0..1);
        }
    }
}
