//! The singing screen's background: a video frame, a picture or the
//! visualiser, drawn over the whole window before everything else. SPEC section 5.
//!
//! Video frames arrive as three planes (Y, U, V). They go to the GPU as
//! they are, and `shaders/video.frag` turns them into RGB with the video's
//! own colour matrix. Pictures are plain RGBA.

use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use sdl3::gpu::{
    ColorTargetDescription, CommandBuffer, CopyPass, CullMode, Device, GraphicsPipeline,
    GraphicsPipelineTargetInfo, PrimitiveType, RasterizerState, RenderPass, Sampler, ShaderFormat,
    ShaderStage, Texture, TextureCreateInfo, TextureFormat, TextureRegion, TextureSamplerBinding,
    TextureTransferInfo, TextureType, TextureUsage, TransferBuffer, TransferBufferUsage,
    VertexInputState,
};
use sdl3::video::Window;

use tracing::warn;

use super::visualiser::Visuals;
use super::{write_transfer, write_transfer_parts};
use crate::media::picture::Picture;
use crate::media::video::VideoFrame;
use crate::visualiser;

const VERTEX_SHADER: &[u8] = include_bytes!("../../shaders/backdrop.vert.spv");
const VIDEO_SHADER: &[u8] = include_bytes!("../../shaders/video.frag.spv");
const PICTURE_SHADER: &[u8] = include_bytes!("../../shaders/picture.frag.spv");

/// Vulkan wants copies from a buffer to start on a multiple of 4; 16 is safe
/// for every format.
const PLANE_ALIGN: usize = 16;

/// What to draw behind everything.
#[derive(Clone)]
pub enum Backdrop {
    Video(Arc<VideoFrame>),
    Picture(Arc<Picture>),
    Visualiser(Arc<visualiser::Frame>),
}

impl Backdrop {
    fn aspect(&self) -> f32 {
        match self {
            Backdrop::Video(frame) => frame.aspect,
            Backdrop::Picture(picture) => picture.aspect(),
            // Drawn for the window's own shape.
            Backdrop::Visualiser(_) => 0.0,
        }
    }
}

/// The part of a picture to show so that it fills the window without being
/// stretched: the middle, cut at the sides or at top and bottom.
/// `[u0, v0, u1, v1]` in texture coordinates.
pub fn cover_crop(source_aspect: f32, target_width: f32, target_height: f32) -> [f32; 4] {
    let target_aspect = target_width / target_height.max(1.0);
    if source_aspect <= 0.0 || !source_aspect.is_finite() || target_aspect <= 0.0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    if source_aspect > target_aspect {
        // Wider than the window: cut the sides.
        let visible = target_aspect / source_aspect;
        let margin = (1.0 - visible) / 2.0;
        [margin, 0.0, 1.0 - margin, 1.0]
    } else {
        let visible = source_aspect / target_aspect;
        let margin = (1.0 - visible) / 2.0;
        [0.0, margin, 1.0, 1.0 - margin]
    }
}

struct VideoTextures {
    y: Texture<'static>,
    u: Texture<'static>,
    v: Texture<'static>,
    transfer: TransferBuffer,
    width: u32,
    height: u32,
    chroma: (u32, u32),
    /// Where U and V start in `transfer`.
    offsets: [u32; 3],
    /// The frame now in the textures, and its colour conversion.
    frame_id: u64,
    to_rgb: [[f32; 4]; 3],
}

struct PictureTexture {
    texture: Texture<'static>,
    id: u64,
}

/// Something written to an upload buffer, to be copied in the next copy pass.
pub(super) enum Pending {
    Video,
    Picture {
        transfer: TransferBuffer,
        width: u32,
        height: u32,
    },
}

// Field order matters: textures go before the pipelines' device.
pub(super) struct Backdrops {
    video: Option<VideoTextures>,
    picture: Option<PictureTexture>,
    /// `None` if this GPU can't draw it: the background is then plain.
    visuals: Option<Visuals>,
    video_pipeline: GraphicsPipeline,
    picture_pipeline: GraphicsPipeline,
}

impl Backdrops {
    pub(super) fn new(device: &Device, window: &Window) -> Result<Backdrops> {
        let screen = device.get_swapchain_texture_format(window);
        let visuals = Visuals::new(device, window)
            .inspect_err(|error| warn!("no visualiser: {error:#}"))
            .ok();
        Ok(Backdrops {
            visuals,
            video: None,
            picture: None,
            video_pipeline: create_pipeline(device, screen, VIDEO_SHADER, 3, 1)?,
            picture_pipeline: create_pipeline(device, screen, PICTURE_SHADER, 1, 0)?,
        })
    }

    /// Writes a new frame or picture into an upload buffer, if it isn't on
    /// the GPU already.
    pub(super) fn prepare(
        &mut self,
        device: &Device,
        backdrop: Option<&Backdrop>,
    ) -> Result<Option<Pending>> {
        match backdrop {
            // The visualiser is drawn on the GPU: nothing to upload.
            None | Some(Backdrop::Visualiser(_)) => Ok(None),
            Some(Backdrop::Video(frame)) => {
                if self.video.as_ref().is_some_and(|v| v.frame_id == frame.id) {
                    return Ok(None);
                }
                let textures = self.video_textures(device, frame)?;
                let [y_at, u_at, v_at] = textures.offsets.map(|o| o as usize);
                write_transfer_parts(
                    device,
                    &textures.transfer,
                    &[(y_at, &frame.y), (u_at, &frame.u), (v_at, &frame.v)],
                )?;
                textures.frame_id = frame.id;
                textures.to_rgb = frame.to_rgb;
                Ok(Some(Pending::Video))
            }
            Some(Backdrop::Picture(picture)) => {
                if self.picture.as_ref().is_some_and(|p| p.id == picture.id) {
                    return Ok(None);
                }
                let texture = create_texture(
                    device,
                    TextureFormat::R8g8b8a8Unorm,
                    TextureUsage::SAMPLER,
                    picture.width,
                    picture.height,
                )?;
                let transfer = device
                    .create_transfer_buffer()
                    .with_usage(TransferBufferUsage::UPLOAD)
                    .with_size(u32::try_from(picture.rgba.len()).context("picture too large")?)
                    .build()
                    .context("could not create the picture upload buffer")?;
                write_transfer(device, &transfer, &picture.rgba)?;
                self.picture = Some(PictureTexture {
                    texture,
                    id: picture.id,
                });
                Ok(Some(Pending::Picture {
                    transfer,
                    width: picture.width,
                    height: picture.height,
                }))
            }
        }
    }

    /// The textures for frames of this size, made new when the size changes.
    fn video_textures(
        &mut self,
        device: &Device,
        frame: &VideoFrame,
    ) -> Result<&mut VideoTextures> {
        let fits = self
            .video
            .as_ref()
            .is_some_and(|v| v.width == frame.width && v.height == frame.height);
        if !fits {
            let (cw, ch) = frame.chroma_size();
            let y_len = frame.y.len();
            let u_at = y_len.next_multiple_of(PLANE_ALIGN);
            let v_at = (u_at + frame.u.len()).next_multiple_of(PLANE_ALIGN);
            let total = v_at + frame.v.len();
            let transfer = device
                .create_transfer_buffer()
                .with_usage(TransferBufferUsage::UPLOAD)
                .with_size(u32::try_from(total).context("video frame too large")?)
                .build()
                .context("could not create the video upload buffer")?;
            self.video = Some(VideoTextures {
                y: create_texture(
                    device,
                    TextureFormat::R8Unorm,
                    TextureUsage::SAMPLER,
                    frame.width,
                    frame.height,
                )?,
                u: create_texture(
                    device,
                    TextureFormat::R8Unorm,
                    TextureUsage::SAMPLER,
                    cw,
                    ch,
                )?,
                v: create_texture(
                    device,
                    TextureFormat::R8Unorm,
                    TextureUsage::SAMPLER,
                    cw,
                    ch,
                )?,
                transfer,
                width: frame.width,
                height: frame.height,
                chroma: (cw, ch),
                offsets: [0, u32::try_from(u_at)?, u32::try_from(v_at)?],
                frame_id: 0,
                to_rgb: frame.to_rgb,
            });
        }
        self.video
            .as_mut()
            .ok_or_else(|| anyhow!("video textures missing")) // Impossible: set above.
    }

    /// Draws the visualiser's next steps, if it is the backdrop. After the
    /// copies and before the window's own pass.
    pub(super) fn advance(
        &mut self,
        device: &Device,
        command_buffer: &CommandBuffer,
        sampler: &Sampler,
        backdrop: Option<&Backdrop>,
        target: (f32, f32),
    ) {
        if let (Some(Backdrop::Visualiser(frame)), Some(visuals)) = (backdrop, &mut self.visuals)
            && let Err(error) =
                visuals.advance(device, command_buffer, sampler, frame, target.0 / target.1)
        {
            // Not worth stopping the song for, or trying again.
            warn!("no visualiser: {error:#}");
            self.visuals = None;
        }
    }

    /// Copies what `prepare` wrote into the textures.
    pub(super) fn upload(&self, copy: &CopyPass, pending: &Pending) {
        match pending {
            Pending::Video => {
                let Some(video) = &self.video else { return };
                let sizes = [(video.width, video.height), video.chroma, video.chroma];
                for ((texture, offset), (w, h)) in [&video.y, &video.u, &video.v]
                    .into_iter()
                    .zip(video.offsets)
                    .zip(sizes)
                {
                    copy.upload_to_gpu_texture(
                        TextureTransferInfo::new()
                            .with_transfer_buffer(&video.transfer)
                            .with_offset(offset)
                            .with_pixels_per_row(w)
                            .with_rows_per_layer(h),
                        TextureRegion::new()
                            .with_texture(texture)
                            .with_width(w)
                            .with_height(h)
                            .with_depth(1),
                        // The GPU may still be drawing the last frame: give
                        // us fresh memory rather than wait for it.
                        true,
                    );
                }
            }
            Pending::Picture {
                transfer,
                width,
                height,
            } => {
                let Some(picture) = &self.picture else { return };
                copy.upload_to_gpu_texture(
                    TextureTransferInfo::new()
                        .with_transfer_buffer(transfer)
                        .with_offset(0)
                        .with_pixels_per_row(*width)
                        .with_rows_per_layer(*height),
                    TextureRegion::new()
                        .with_texture(&picture.texture)
                        .with_width(*width)
                        .with_height(*height)
                        .with_depth(1),
                    false,
                );
            }
        }
    }

    /// Draws the backdrop over the whole target.
    pub(super) fn draw(
        &self,
        pass: &RenderPass,
        command_buffer: &CommandBuffer,
        sampler: &Sampler,
        backdrop: &Backdrop,
        target: (f32, f32),
    ) {
        let crop = cover_crop(backdrop.aspect(), target.0, target.1);
        match backdrop {
            Backdrop::Video(_) => {
                let Some(video) = &self.video else { return };
                pass.bind_graphics_pipeline(&self.video_pipeline);
                let bindings: Vec<TextureSamplerBinding> = [&video.y, &video.u, &video.v]
                    .into_iter()
                    .map(|t| {
                        TextureSamplerBinding::new()
                            .with_texture(t)
                            .with_sampler(sampler)
                    })
                    .collect();
                pass.bind_fragment_samplers(0, &bindings);
                command_buffer.push_vertex_uniform_data(0, &crop);
                command_buffer.push_fragment_uniform_data(0, &video.to_rgb);
            }
            Backdrop::Picture(_) => {
                let Some(picture) = &self.picture else { return };
                pass.bind_graphics_pipeline(&self.picture_pipeline);
                pass.bind_fragment_samplers(
                    0,
                    &[TextureSamplerBinding::new()
                        .with_texture(&picture.texture)
                        .with_sampler(sampler)],
                );
                command_buffer.push_vertex_uniform_data(0, &crop);
            }
            Backdrop::Visualiser(frame) => {
                if let Some(visuals) = &self.visuals {
                    let aspect = target.0 / target.1;
                    visuals.draw(pass, command_buffer, sampler, frame, aspect);
                }
                return;
            }
        }
        pass.draw_primitives(6, 1, 0, 0);
    }

    /// True if `backdrop` is the one on the GPU, so it can be drawn.
    pub(super) fn has(&self, backdrop: &Backdrop) -> bool {
        match backdrop {
            Backdrop::Video(frame) => self.video.as_ref().is_some_and(|v| v.frame_id == frame.id),
            Backdrop::Picture(picture) => self.picture.as_ref().is_some_and(|p| p.id == picture.id),
            Backdrop::Visualiser(frame) => self.visuals.as_ref().is_some_and(|v| v.has(frame)),
        }
    }
}

pub(super) fn create_texture(
    device: &Device,
    format: TextureFormat,
    usage: TextureUsage,
    width: u32,
    height: u32,
) -> Result<Texture<'static>> {
    device
        .create_texture(
            TextureCreateInfo::new()
                .with_type(TextureType::_2D)
                .with_format(format)
                .with_usage(usage)
                .with_width(width.max(1))
                .with_height(height.max(1))
                .with_layer_count_or_depth(1)
                .with_num_levels(1),
        )
        .context("could not create a background texture")
}

/// A pipeline drawing one quad over a whole target of `format`.
pub(super) fn create_pipeline(
    device: &Device,
    format: TextureFormat,
    fragment_code: &[u8],
    samplers: u32,
    fragment_uniforms: u32,
) -> Result<GraphicsPipeline> {
    let vertex = device
        .create_shader()
        .with_code(ShaderFormat::SPIRV, VERTEX_SHADER, ShaderStage::Vertex)
        .with_uniform_buffers(1)
        .with_entrypoint(c"main")
        .build()
        .context("could not load the background vertex shader")?;
    let fragment = device
        .create_shader()
        .with_code(ShaderFormat::SPIRV, fragment_code, ShaderStage::Fragment)
        .with_samplers(samplers)
        .with_uniform_buffers(fragment_uniforms)
        .with_entrypoint(c"main")
        .build()
        .context("could not load a background fragment shader")?;
    // Opaque: no blending needed.
    let targets = [ColorTargetDescription::new().with_format(format)];
    device
        .create_graphics_pipeline()
        .with_vertex_shader(&vertex)
        .with_fragment_shader(&fragment)
        .with_primitive_type(PrimitiveType::TriangleList)
        .with_vertex_input_state(VertexInputState::new())
        .with_rasterizer_state(RasterizerState::new().with_cull_mode(CullMode::None))
        .with_target_info(
            GraphicsPipelineTargetInfo::new().with_color_target_descriptions(&targets),
        )
        .build()
        .context("could not create the background pipeline")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_shape_shows_everything() {
        assert_eq!(cover_crop(16.0 / 9.0, 1280.0, 720.0), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_wider_video_loses_its_sides() {
        // 2.4:1 film in a 16:9 window.
        let [u0, v0, u1, v1] = cover_crop(2.4, 1920.0, 1080.0);
        assert!((u1 - u0 - (16.0 / 9.0) / 2.4).abs() < 1e-5);
        assert!((u0 + u1 - 1.0).abs() < 1e-6);
        assert_eq!((v0, v1), (0.0, 1.0));
    }

    #[test]
    fn a_square_cover_loses_top_and_bottom() {
        let [u0, v0, u1, v1] = cover_crop(1.0, 1280.0, 720.0);
        assert_eq!((u0, u1), (0.0, 1.0));
        assert!((v1 - v0 - 0.5625).abs() < 1e-6);
    }

    #[test]
    fn nonsense_shows_everything() {
        assert_eq!(cover_crop(0.0, 1280.0, 720.0), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(cover_crop(f32::NAN, 1280.0, 720.0), [0.0, 0.0, 1.0, 1.0]);
    }
}
