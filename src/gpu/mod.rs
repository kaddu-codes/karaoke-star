//! Drawing with the SDL3 GPU API (Vulkan on Linux).
//!
//! One pipeline draws everything as instanced quads: rounded rectangles
//! (with outline, glow and hatching) and glyphs from the text atlas. Screens
//! fill a `DrawList`; `render` uploads it and draws it in one pass.

pub mod atlas;
pub mod backdrop;
pub mod draw;
pub mod text;
mod visualiser;

use std::ffi::CStr;

use anyhow::{Context, Result, anyhow};
use sdl3::VideoSubsystem;
use sdl3::gpu::{
    BlendFactor, BlendOp, Buffer, BufferBinding, BufferRegion, BufferUsageFlags,
    ColorTargetBlendState, ColorTargetDescription, ColorTargetInfo, CullMode, Device, Filter,
    GraphicsPipeline, GraphicsPipelineTargetInfo, LoadOp, PrimitiveType, RasterizerState, Sampler,
    SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode, ShaderFormat, ShaderStage, StoreOp,
    Texture, TextureCreateInfo, TextureFormat, TextureRegion, TextureSamplerBinding,
    TextureTransferInfo, TextureType, TextureUsage, TransferBuffer, TransferBufferLocation,
    TransferBufferUsage, VertexAttribute, VertexBufferDescription, VertexElementFormat,
    VertexInputRate, VertexInputState,
};
use sdl3::pixels::Color;
use sdl3::video::Window;
use tracing::warn;

use crate::library::thumbs::THUMB_SIZE;
use crate::theme::Rgba;
use backdrop::Backdrops;
use draw::{COVER_GRID, CoverUpload, DrawList, Instance};
use text::{ATLAS_SIZE, Upload};

const VERTEX_SHADER: &[u8] = include_bytes!("../../shaders/quad.vert.spv");
const FRAGMENT_SHADER: &[u8] = include_bytes!("../../shaders/quad.frag.spv");

/// Room for this many instances at first; grows when needed.
const FIRST_CAPACITY: usize = 4096;

// Field order matters: Rust drops fields from the top down, and everything
// made from the device must go before the device itself.
pub struct Gpu {
    pipeline: GraphicsPipeline,
    backdrops: Backdrops,
    atlas: Texture<'static>,
    /// Cover thumbnails, `COVER_GRID` squared slots of `THUMB_SIZE`.
    covers: Texture<'static>,
    sampler: Sampler,
    instances: Option<InstanceBuffers>,
    device: Device,
}

/// What a frame's copies read from, kept until the frame is submitted.
struct Staged {
    _glyphs: Option<(TransferBuffer, Vec<u32>)>,
    _covers: Option<TransferBuffer>,
    _backdrop: Option<backdrop::Pending>,
}

struct InstanceBuffers {
    gpu: Buffer,
    transfer: TransferBuffer,
    capacity: usize,
}

impl Gpu {
    /// Creates the GPU device, attaches it to the window and builds the
    /// pipeline.
    ///
    /// Debug builds ask for Vulkan validation. If that fails (for example
    /// because the validation layers are not installed), try again without it.
    pub fn new(video: &VideoSubsystem, window: &Window) -> Result<Self> {
        let want_debug = cfg!(debug_assertions);
        let device = match Device::new(video, ShaderFormat::SPIRV, want_debug) {
            Ok(device) => device,
            Err(err) if want_debug => {
                warn!("GPU debug mode unavailable ({err}), continuing without it");
                Device::new(video, ShaderFormat::SPIRV, false)
                    .map_err(|e| anyhow!("no usable Vulkan GPU: {e}"))?
            }
            Err(err) => return Err(anyhow!("no usable Vulkan GPU: {err}")),
        };
        let device = device
            .with_window(window)
            .context("could not attach the GPU to the window")?;

        let pipeline = create_pipeline(&device, window)?;
        let backdrops = Backdrops::new(&device, window)?;
        let atlas = device
            .create_texture(
                TextureCreateInfo::new()
                    .with_type(TextureType::_2D)
                    .with_format(TextureFormat::R8Unorm)
                    .with_usage(TextureUsage::SAMPLER)
                    .with_width(ATLAS_SIZE)
                    .with_height(ATLAS_SIZE)
                    .with_layer_count_or_depth(1)
                    .with_num_levels(1),
            )
            .context("could not create the glyph texture")?;
        let covers = device
            .create_texture(
                TextureCreateInfo::new()
                    .with_type(TextureType::_2D)
                    .with_format(TextureFormat::R8g8b8a8Unorm)
                    .with_usage(TextureUsage::SAMPLER)
                    .with_width(THUMB_SIZE * COVER_GRID)
                    .with_height(THUMB_SIZE * COVER_GRID)
                    .with_layer_count_or_depth(1)
                    .with_num_levels(1),
            )
            .context("could not create the cover texture")?;
        let sampler = device
            .create_sampler(
                SamplerCreateInfo::new()
                    .with_min_filter(Filter::Linear)
                    .with_mag_filter(Filter::Linear)
                    .with_mipmap_mode(SamplerMipmapMode::Nearest)
                    .with_address_mode_u(SamplerAddressMode::ClampToEdge)
                    .with_address_mode_v(SamplerAddressMode::ClampToEdge)
                    .with_address_mode_w(SamplerAddressMode::ClampToEdge),
            )
            .context("could not create the glyph sampler")?;

        Ok(Self {
            pipeline,
            backdrops,
            atlas,
            covers,
            sampler,
            instances: None,
            device,
        })
    }

    /// The backend SDL picked, normally "vulkan".
    pub fn driver_name(&self) -> String {
        // SAFETY: `self.device` owns a valid SDL_GPUDevice for as long as `self`
        // lives. SDL returns either null or a static, NUL-terminated string.
        unsafe {
            let name = sdl3::sys::gpu::SDL_GetGPUDeviceDriver(self.device.raw());
            if name.is_null() {
                return "unknown".to_string();
            }
            CStr::from_ptr(name).to_string_lossy().into_owned()
        }
    }

    /// Fills the window with one colour and shows it.
    pub fn clear(&mut self, window: &Window, color: Rgba) -> Result<()> {
        let (w, h) = window.size_in_pixels();
        self.render(window, &DrawList::new(w, h, color), Vec::new())
    }

    /// Uploads new glyphs and the list, draws it and shows the result.
    /// Waits for the display when it is ahead, which paces the frames.
    pub fn render(&mut self, window: &Window, list: &DrawList, uploads: Vec<Upload>) -> Result<()> {
        let command_buffer = self
            .device
            .acquire_command_buffer()
            .context("could not get a GPU command buffer")?;
        // The transfer buffers must live until the work is submitted.
        let _staged = self.copy_in(&command_buffer, list, &uploads)?;
        match command_buffer.wait_and_acquire_swapchain_texture(window) {
            Ok(Some(swapchain)) => {
                self.draw_into(&command_buffer, &swapchain, list)?;
            }
            // No swapchain image, for example while the window is minimised.
            // The copies above still have to happen, so submit anyway.
            Ok(None) => {}
            Err(err) => warn!("no swapchain image this frame: {err}"),
        }
        command_buffer
            .submit()
            .context("could not submit GPU work")?;
        Ok(())
    }

    /// Draws `list` like `render`, but into a texture of the window's size
    /// and format instead of the window, and hands back its pixels: RGB, 8
    /// bits each, row by row. For screenshots while developing
    /// (`KS_SHOT`); slow, as it waits for the GPU.
    pub fn capture(
        &mut self,
        window: &Window,
        list: &DrawList,
        uploads: Vec<Upload>,
    ) -> Result<(u32, u32, Vec<u8>)> {
        let (width, height) = window.size_in_pixels();
        let format = self.device.get_swapchain_texture_format(window);
        let target = self
            .device
            .create_texture(
                TextureCreateInfo::new()
                    .with_type(TextureType::_2D)
                    .with_format(format)
                    .with_usage(TextureUsage::COLOR_TARGET)
                    .with_width(width)
                    .with_height(height)
                    .with_layer_count_or_depth(1)
                    .with_num_levels(1),
            )
            .context("could not create the screenshot texture")?;
        let bytes = width * height * 4;
        let download = self
            .device
            .create_transfer_buffer()
            .with_usage(TransferBufferUsage::DOWNLOAD)
            .with_size(bytes)
            .build()
            .context("could not create the screenshot buffer")?;
        let command_buffer = self
            .device
            .acquire_command_buffer()
            .context("could not get a GPU command buffer")?;
        let _staged = self.copy_in(&command_buffer, list, &uploads)?;
        self.draw_into(&command_buffer, &target, list)?;
        let copy = self
            .device
            .begin_copy_pass(&command_buffer)
            .context("could not start a GPU copy")?;
        let region = sdl3::sys::gpu::SDL_GPUTextureRegion {
            texture: target.raw(),
            w: width,
            h: height,
            d: 1,
            ..Default::default()
        };
        let destination = sdl3::sys::gpu::SDL_GPUTextureTransferInfo {
            transfer_buffer: download.raw(),
            offset: 0,
            pixels_per_row: width,
            rows_per_layer: height,
        };
        // SAFETY: the copy pass, texture and transfer buffer are valid for
        // the call, the region lies inside the texture and the buffer holds
        // its 4 bytes per pixel.
        unsafe {
            sdl3::sys::gpu::SDL_DownloadFromGPUTexture(copy.raw(), &region, &destination);
        }
        self.device.end_copy_pass(copy);
        let fence = command_buffer
            .submit_and_acquire_fence(&self.device)
            .context("could not submit GPU work")?;
        self.device
            .wait_fences(true, &[fence])
            .context("the GPU did not finish")?;
        // SAFETY: the GPU has finished (the fence), so the buffer can be
        // mapped; SDL returns null or a pointer to `bytes` bytes, read
        // before unmapping.
        let raw = unsafe {
            let ptr =
                sdl3::sys::gpu::SDL_MapGPUTransferBuffer(self.device.raw(), download.raw(), false)
                    .cast::<u8>();
            if ptr.is_null() {
                return Err(anyhow!("could not read the screenshot"));
            }
            let copy = std::slice::from_raw_parts(ptr, bytes as usize).to_vec();
            sdl3::sys::gpu::SDL_UnmapGPUTransferBuffer(self.device.raw(), download.raw());
            copy
        };
        let bgra = matches!(
            format,
            TextureFormat::B8g8r8a8Unorm | TextureFormat::B8g8r8a8UnormSrgb
        );
        let rgb = raw
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                if bgra {
                    [p[2], p[1], p[0]]
                } else {
                    [p[0], p[1], p[2]]
                }
            })
            .collect();
        Ok((width, height, rgb))
    }

    /// One render pass of `list` into `target`.
    fn draw_into(
        &mut self,
        command_buffer: &sdl3::gpu::CommandBuffer,
        target: &Texture<'_>,
        list: &DrawList,
    ) -> Result<()> {
        let count = list.instances.len();
        let screen = [target.width() as f32, target.height() as f32, 0.0, 0.0];
        let targets = [ColorTargetInfo::default()
            .with_texture(target)
            .with_load_op(LoadOp::CLEAR)
            .with_store_op(StoreOp::STORE)
            .with_clear_color(to_sdl_color(list.clear))];
        // The visualiser draws into its own textures first.
        self.backdrops.advance(
            &self.device,
            command_buffer,
            &self.sampler,
            list.backdrop.as_ref(),
            (screen[0], screen[1]),
        );
        let pass = self
            .device
            .begin_render_pass(command_buffer, &targets, None)
            .context("could not start a render pass")?;
        if let Some(backdrop) = &list.backdrop
            && self.backdrops.has(backdrop)
        {
            self.backdrops.draw(
                &pass,
                command_buffer,
                &self.sampler,
                backdrop,
                (screen[0], screen[1]),
            );
        }
        if let Some(buffers) = &self.instances
            && count > 0
        {
            pass.bind_graphics_pipeline(&self.pipeline);
            pass.bind_vertex_buffers(
                0,
                &[BufferBinding::new()
                    .with_buffer(&buffers.gpu)
                    .with_offset(0)],
            );
            pass.bind_fragment_samplers(
                0,
                &[
                    TextureSamplerBinding::new()
                        .with_texture(&self.atlas)
                        .with_sampler(&self.sampler),
                    TextureSamplerBinding::new()
                        .with_texture(&self.covers)
                        .with_sampler(&self.sampler),
                ],
            );
            command_buffer.push_vertex_uniform_data(0, &screen);
            let cover_texture = (crate::library::thumbs::THUMB_SIZE * draw::COVER_GRID) as f32;
            command_buffer.push_fragment_uniform_data(0, &list.record_uniforms(cover_texture));
            pass.draw_primitives(6, count, 0, 0);
        }
        self.device.end_render_pass(pass);
        Ok(())
    }

    /// Records the copies of a frame: the instances, glyph pixels into the
    /// atlas, covers and the background. Returns the transfer buffers,
    /// which must be kept until the command buffer is submitted.
    fn copy_in(
        &mut self,
        command_buffer: &sdl3::gpu::CommandBuffer,
        list: &DrawList,
        uploads: &[Upload],
    ) -> Result<Staged> {
        let count = list.instances.len();
        if count > 0 {
            self.ensure_capacity(count)?;
        }
        let glyph_transfer = self.glyph_transfer(uploads)?;
        let cover_transfer = self.cover_transfer(&list.cover_uploads)?;
        let backdrop_upload = self
            .backdrops
            .prepare(&self.device, list.backdrop.as_ref())?;
        // Copy first: the instances, glyph pixels into the atlas, and the
        // background.
        if count > 0
            || glyph_transfer.is_some()
            || cover_transfer.is_some()
            || backdrop_upload.is_some()
        {
            let copy = self
                .device
                .begin_copy_pass(command_buffer)
                .context("could not start a GPU copy")?;
            if let Some(buffers) = &self.instances
                && count > 0
            {
                let bytes = instance_bytes(&list.instances);
                write_transfer(&self.device, &buffers.transfer, bytes)?;
                copy.upload_to_gpu_buffer(
                    TransferBufferLocation::new()
                        .with_transfer_buffer(&buffers.transfer)
                        .with_offset(0),
                    BufferRegion::new()
                        .with_buffer(&buffers.gpu)
                        .with_offset(0)
                        .with_size(bytes.len() as u32),
                    true,
                );
            }
            if let Some((transfer, offsets)) = &glyph_transfer {
                for (upload, &offset) in uploads.iter().zip(offsets) {
                    copy.upload_to_gpu_texture(
                        TextureTransferInfo::new()
                            .with_transfer_buffer(transfer)
                            .with_offset(offset)
                            .with_pixels_per_row(upload.width)
                            .with_rows_per_layer(upload.height),
                        TextureRegion::new()
                            .with_texture(&self.atlas)
                            .with_x(upload.x)
                            .with_y(upload.y)
                            .with_width(upload.width)
                            .with_height(upload.height)
                            .with_depth(1),
                        // Keep what is already in the atlas.
                        false,
                    );
                }
            }
            if let Some(transfer) = &cover_transfer {
                let slot_bytes = THUMB_SIZE * THUMB_SIZE * 4;
                for (i, upload) in list.cover_uploads.iter().enumerate() {
                    let slot = upload.slot as u32;
                    copy.upload_to_gpu_texture(
                        TextureTransferInfo::new()
                            .with_transfer_buffer(transfer)
                            .with_offset(i as u32 * slot_bytes)
                            .with_pixels_per_row(THUMB_SIZE)
                            .with_rows_per_layer(THUMB_SIZE),
                        TextureRegion::new()
                            .with_texture(&self.covers)
                            .with_x(slot % COVER_GRID * THUMB_SIZE)
                            .with_y(slot / COVER_GRID * THUMB_SIZE)
                            .with_width(THUMB_SIZE)
                            .with_height(THUMB_SIZE)
                            .with_depth(1),
                        false,
                    );
                }
            }
            if let Some(pending) = &backdrop_upload {
                self.backdrops.upload(&copy, pending);
            }
            self.device.end_copy_pass(copy);
        }

        Ok(Staged {
            _glyphs: glyph_transfer,
            _covers: cover_transfer,
            _backdrop: backdrop_upload,
        })
    }

    fn ensure_capacity(&mut self, count: usize) -> Result<()> {
        if self.instances.as_ref().is_some_and(|b| b.capacity >= count) {
            return Ok(());
        }
        let capacity = count.next_power_of_two().max(FIRST_CAPACITY);
        let bytes = u32::try_from(capacity * size_of::<Instance>())
            .context("too much to draw in one frame")?;
        let gpu = self
            .device
            .create_buffer()
            .with_usage(BufferUsageFlags::VERTEX)
            .with_size(bytes)
            .build()
            .context("could not create the vertex buffer")?;
        let transfer = self
            .device
            .create_transfer_buffer()
            .with_usage(TransferBufferUsage::UPLOAD)
            .with_size(bytes)
            .build()
            .context("could not create the upload buffer")?;
        self.instances = Some(InstanceBuffers {
            gpu,
            transfer,
            capacity,
        });
        Ok(())
    }

    /// One upload buffer with every cover in it, one after the other. A
    /// cover of the wrong size is left out, so the offsets stay right.
    fn cover_transfer(&self, uploads: &[CoverUpload]) -> Result<Option<TransferBuffer>> {
        if uploads.is_empty() {
            return Ok(None);
        }
        let slot_bytes = (THUMB_SIZE * THUMB_SIZE * 4) as usize;
        let total = u32::try_from(slot_bytes * uploads.len()).context("too many covers at once")?;
        let transfer = self
            .device
            .create_transfer_buffer()
            .with_usage(TransferBufferUsage::UPLOAD)
            .with_size(total)
            .build()
            .context("could not create the cover upload buffer")?;
        let parts: Vec<(usize, &[u8])> = uploads
            .iter()
            .enumerate()
            .filter(|(_, u)| u.pixels.len() == slot_bytes)
            .map(|(i, u)| (i * slot_bytes, u.pixels.as_slice()))
            .collect();
        write_transfer_parts(&self.device, &transfer, &parts)?;
        Ok(Some(transfer))
    }

    /// One upload buffer with every new glyph in it, and where each starts.
    fn glyph_transfer(&self, uploads: &[Upload]) -> Result<Option<(TransferBuffer, Vec<u32>)>> {
        if uploads.is_empty() {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        let mut offsets = Vec::with_capacity(uploads.len());
        for upload in uploads {
            // Start each glyph on a 4-byte boundary, which Vulkan likes.
            while !bytes.len().is_multiple_of(4) {
                bytes.push(0);
            }
            offsets.push(u32::try_from(bytes.len()).context("glyph upload too large")?);
            bytes.extend_from_slice(&upload.pixels);
        }
        let transfer = self
            .device
            .create_transfer_buffer()
            .with_usage(TransferBufferUsage::UPLOAD)
            .with_size(u32::try_from(bytes.len()).context("glyph upload too large")?)
            .build()
            .context("could not create the glyph upload buffer")?;
        write_transfer(&self.device, &transfer, &bytes)?;
        // Dropping `transfer` later is fine: SDL keeps it until the GPU is done.
        Ok(Some((transfer, offsets)))
    }
}

fn create_pipeline(device: &Device, window: &Window) -> Result<GraphicsPipeline> {
    let vertex = device
        .create_shader()
        .with_code(ShaderFormat::SPIRV, VERTEX_SHADER, ShaderStage::Vertex)
        .with_uniform_buffers(1)
        .with_entrypoint(c"main")
        .build()
        .context("could not load the vertex shader")?;
    let fragment = device
        .create_shader()
        .with_code(ShaderFormat::SPIRV, FRAGMENT_SHADER, ShaderStage::Fragment)
        .with_samplers(2)
        .with_uniform_buffers(1)
        .with_entrypoint(c"main")
        .build()
        .context("could not load the fragment shader")?;

    // Seven vec4 per instance, in `Instance` order.
    let attributes: Vec<VertexAttribute> = (0..7u32)
        .map(|i| {
            VertexAttribute::new()
                .with_location(i)
                .with_buffer_slot(0)
                .with_format(VertexElementFormat::Float4)
                .with_offset(i * 16)
        })
        .collect();
    let buffers = [VertexBufferDescription::new()
        .with_slot(0)
        .with_pitch(size_of::<Instance>() as u32)
        .with_input_rate(VertexInputRate::Instance)
        .with_instance_step_rate(0)];
    // Premultiplied alpha: the shader multiplies colours by their alpha.
    let blend = ColorTargetBlendState::new()
        .with_enable_blend(true)
        .with_src_color_blendfactor(BlendFactor::One)
        .with_dst_color_blendfactor(BlendFactor::OneMinusSrcAlpha)
        .with_color_blend_op(BlendOp::Add)
        .with_src_alpha_blendfactor(BlendFactor::One)
        .with_dst_alpha_blendfactor(BlendFactor::OneMinusSrcAlpha)
        .with_alpha_blend_op(BlendOp::Add);
    let targets = [ColorTargetDescription::new()
        .with_format(device.get_swapchain_texture_format(window))
        .with_blend_state(blend)];

    device
        .create_graphics_pipeline()
        .with_vertex_shader(&vertex)
        .with_fragment_shader(&fragment)
        .with_primitive_type(PrimitiveType::TriangleList)
        .with_vertex_input_state(
            VertexInputState::new()
                .with_vertex_buffer_descriptions(&buffers)
                .with_vertex_attributes(&attributes),
        )
        .with_rasterizer_state(RasterizerState::new().with_cull_mode(CullMode::None))
        .with_target_info(
            GraphicsPipelineTargetInfo::new().with_color_target_descriptions(&targets),
        )
        .build()
        .context("could not create the drawing pipeline")
}

fn instance_bytes(instances: &[Instance]) -> &[u8] {
    // SAFETY: `Instance` is `repr(C)` and made only of `f32` arrays, so it has
    // no padding and every byte is initialised. The slice covers exactly the
    // memory of `instances` and lives as long as it.
    unsafe { std::slice::from_raw_parts(instances.as_ptr().cast::<u8>(), size_of_val(instances)) }
}

/// Copies `bytes` to the start of a transfer buffer.
fn write_transfer(device: &Device, transfer: &TransferBuffer, bytes: &[u8]) -> Result<()> {
    write_transfer_parts(device, transfer, &[(0, bytes)])
}

/// Copies each `(offset, bytes)` into a transfer buffer. The sdl3 crate's
/// own `map` doesn't check for failure, so this calls SDL directly.
fn write_transfer_parts(
    device: &Device,
    transfer: &TransferBuffer,
    parts: &[(usize, &[u8])],
) -> Result<()> {
    let size = transfer.len() as usize;
    if parts
        .iter()
        .any(|(offset, bytes)| offset.checked_add(bytes.len()).is_none_or(|end| end > size))
    {
        return Err(anyhow!("upload larger than its buffer"));
    }
    // SAFETY: both handles are valid for the duration of the call. Mapping
    // with `cycle = true` gives memory the GPU is not reading. SDL returns
    // null on failure, which we check, and otherwise at least
    // `transfer.len()` writable bytes. Every part was checked above to end
    // within that, and parts come from separate slices, so source and
    // destination never overlap.
    unsafe {
        let memory = sdl3::sys::gpu::SDL_MapGPUTransferBuffer(device.raw(), transfer.raw(), true)
            .cast::<u8>();
        if memory.is_null() {
            return Err(anyhow!(
                "could not map a GPU upload buffer: {}",
                sdl3::get_error()
            ));
        }
        for (offset, bytes) in parts {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.add(*offset), bytes.len());
        }
        sdl3::sys::gpu::SDL_UnmapGPUTransferBuffer(device.raw(), transfer.raw());
    }
    Ok(())
}

fn to_sdl_color(c: Rgba) -> Color {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::RGBA(byte(c.r), byte(c.g), byte(c.b), byte(c.a))
}
