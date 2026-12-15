//! Drawing with the SDL3 GPU API (Vulkan on Linux).
//!
//! Milestone 0 only clears the screen. Pipelines, textures and text come later.

use std::ffi::CStr;

use anyhow::{Context, Result, anyhow};
use sdl3::VideoSubsystem;
use sdl3::gpu::{ColorTargetInfo, Device, LoadOp, ShaderFormat, StoreOp};
use sdl3::pixels::Color;
use sdl3::video::Window;
use tracing::warn;

pub struct Gpu {
    device: Device,
}

impl Gpu {
    /// Creates the GPU device and attaches it to the window.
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
        Ok(Self { device })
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
    pub fn clear(&self, window: &Window, color: Color) -> Result<()> {
        let mut command_buffer = self
            .device
            .acquire_command_buffer()
            .context("could not get a GPU command buffer")?;
        match command_buffer.wait_and_acquire_swapchain_texture(window) {
            Ok(Some(swapchain)) => {
                let targets = [ColorTargetInfo::default()
                    .with_texture(&swapchain)
                    .with_load_op(LoadOp::CLEAR)
                    .with_store_op(StoreOp::STORE)
                    .with_clear_color(color)];
                let pass = self
                    .device
                    .begin_render_pass(&command_buffer, &targets, None)
                    .context("could not start a render pass")?;
                self.device.end_render_pass(pass);
                command_buffer
                    .submit()
                    .context("could not submit GPU work")?;
            }
            // No swapchain image, for example while the window is minimised.
            // Skip this frame.
            Ok(None) => command_buffer.cancel(),
            Err(err) => {
                command_buffer.cancel();
                warn!("no swapchain image this frame: {err}");
            }
        }
        Ok(())
    }
}
