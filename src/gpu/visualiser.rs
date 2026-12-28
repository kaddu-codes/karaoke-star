//! Draws the visualiser (`crate::visualiser`). Each step draws the last
//! picture, moved and faded, into a second texture with the music on top;
//! then the two swap. The newest is stretched over the window.

use anyhow::{Context, Result};
use sdl3::gpu::{
    ColorTargetInfo, CommandBuffer, Device, GraphicsPipeline, LoadOp, RenderPass, Sampler, StoreOp,
    Texture, TextureFormat, TextureSamplerBinding, TextureUsage,
};
use sdl3::pixels::Color;
use sdl3::video::Window;

use super::backdrop::{create_pipeline, create_texture};
use crate::visualiser::{ASPECT, Frame, Uniforms};

const STEP_SHADER: &[u8] = include_bytes!("../../shaders/visualiser_step.frag.spv");
const SHOW_SHADER: &[u8] = include_bytes!("../../shaders/visualiser.frag.spv");

/// The trails' size: soft anyway, so smaller than the window is fine. The
/// shapes know the window's own shape, so nothing looks stretched.
const WIDTH: u32 = 1024;
const HEIGHT: u32 = 576;
/// Finer than 8 bits, or faint trails would never fade out.
const FORMAT: TextureFormat = TextureFormat::R16g16b16a16Float;

const EVERYTHING: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

// Field order matters: textures go before the pipelines' device.
pub(super) struct Visuals {
    /// The two pictures, made when first needed.
    pictures: Option<[Texture<'static>; 2]>,
    /// Which of them is the newest.
    newest: usize,
    /// The frame drawn last, and the visualiser it came from.
    frame_id: u64,
    run: u64,
    step_pipeline: GraphicsPipeline,
    show_pipeline: GraphicsPipeline,
}

impl Visuals {
    pub(super) fn new(device: &Device, window: &Window) -> Result<Visuals> {
        let screen = device.get_swapchain_texture_format(window);
        Ok(Visuals {
            pictures: None,
            newest: 0,
            frame_id: 0,
            run: 0,
            step_pipeline: create_pipeline(device, FORMAT, STEP_SHADER, 1, 1)?,
            show_pipeline: create_pipeline(device, screen, SHOW_SHADER, 1, 1)?,
        })
    }

    /// Makes the steps up to `frame`, unless it is already drawn. Outside
    /// any other pass, before the window's own.
    pub(super) fn advance(
        &mut self,
        device: &Device,
        command_buffer: &CommandBuffer,
        sampler: &Sampler,
        frame: &Frame,
        aspect: f32,
    ) -> Result<()> {
        if self.frame_id == frame.id {
            return Ok(());
        }
        let pictures = match &mut self.pictures {
            Some(pictures) => pictures,
            none => {
                let make = || {
                    let usage = TextureUsage::SAMPLER | TextureUsage::COLOR_TARGET;
                    create_texture(device, FORMAT, usage, WIDTH, HEIGHT)
                };
                none.insert([make()?, make()?])
            }
        };
        // Another song's trails don't belong here.
        if self.run != frame.run {
            let pass = begin(device, command_buffer, &pictures[self.newest])?;
            device.end_render_pass(pass);
            self.run = frame.run;
        }
        let uniforms = with_aspect(frame, aspect);
        for _ in 0..frame.steps {
            let next = 1 - self.newest;
            let pass = begin(device, command_buffer, &pictures[next])?;
            pass.bind_graphics_pipeline(&self.step_pipeline);
            draw_over_all(
                &pass,
                command_buffer,
                sampler,
                &pictures[self.newest],
                &uniforms,
            );
            device.end_render_pass(pass);
            self.newest = next;
        }
        self.frame_id = frame.id;
        Ok(())
    }

    /// True if `frame` is the one drawn last, so it can be shown.
    pub(super) fn has(&self, frame: &Frame) -> bool {
        self.pictures.is_some() && self.frame_id == frame.id
    }

    /// Shows the newest picture over the whole target.
    pub(super) fn draw(
        &self,
        pass: &RenderPass,
        command_buffer: &CommandBuffer,
        sampler: &Sampler,
        frame: &Frame,
        aspect: f32,
    ) {
        let Some(pictures) = &self.pictures else {
            return;
        };
        pass.bind_graphics_pipeline(&self.show_pipeline);
        let uniforms = with_aspect(frame, aspect);
        draw_over_all(
            pass,
            command_buffer,
            sampler,
            &pictures[self.newest],
            &uniforms,
        );
    }
}

fn with_aspect(frame: &Frame, aspect: f32) -> Uniforms {
    let mut uniforms = frame.uniforms;
    uniforms[ASPECT.0][ASPECT.1] = aspect;
    uniforms
}

/// Starts drawing into `target`, from black.
fn begin(
    device: &Device,
    command_buffer: &CommandBuffer,
    target: &Texture<'static>,
) -> Result<RenderPass> {
    let targets = [ColorTargetInfo::default()
        .with_texture(target)
        .with_load_op(LoadOp::CLEAR)
        .with_store_op(StoreOp::STORE)
        .with_clear_color(Color::RGBA(0, 0, 0, 255))];
    device
        .begin_render_pass(command_buffer, &targets, None)
        .context("could not start a visualiser pass")
}

/// One quad over everything, reading `source`.
fn draw_over_all(
    pass: &RenderPass,
    command_buffer: &CommandBuffer,
    sampler: &Sampler,
    source: &Texture<'static>,
    uniforms: &Uniforms,
) {
    pass.bind_fragment_samplers(
        0,
        &[TextureSamplerBinding::new()
            .with_texture(source)
            .with_sampler(sampler)],
    );
    command_buffer.push_vertex_uniform_data(0, &EVERYTHING);
    command_buffer.push_fragment_uniform_data(0, uniforms);
    pass.draw_primitives(6, 1, 0, 0);
}
