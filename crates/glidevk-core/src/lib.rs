//! GlideVK core — backend-agnostic translation of the 3dfx Glide pipeline.
//!
//! This crate holds everything that is *not* tied to the `glide2x` / `glide3x`
//! DLL entry points or to a particular OS: the Glide state machine, texture
//! format conversion, linear-framebuffer emulation, and the
//! state-hash -> fragment-shader pipeline cache that targets Vulkan.
//!
//! The thin per-API shells (`glide3x`, and later `glide2x`) call into here.
//!
//! ## Architecture
//!
//! ```text
//! glide3x.dll entry ──▶ Context ──▶ State ──▶ PipelineCache ──▶ Vulkan
//!                                     │
//!                                     ├─ TextureCache  (format conversion)
//!                                     └─ Lfb           (framebuffer r/w)
//! ```
//!
//! Reference semantics come from the open 3dfx Glide SDK (SPDX: `Glide`).

pub mod lfb;
pub mod magnify;
pub mod pipeline;
pub mod state;
pub mod texture;
pub mod types;
pub mod win32;

#[cfg(feature = "vulkan")]
pub mod vk;

pub use state::State;
pub use types::*;

/// A single Glide rendering context — one per `grSstWinOpen`.
///
/// Owns the Glide state machine plus the caches that turn that state into
/// Vulkan work. The Vulkan device itself lives behind the `vulkan` feature so
/// the core can be exercised (state transitions, format conversion) on hosts
/// without a Vulkan loader.
#[derive(Default)]
pub struct Context {
    pub state: State,
    pub textures: texture::TextureCache,
    pub pipelines: pipeline::PipelineCache,
    /// Last `grBufferClear` color; presented by the next `grBufferSwap`.
    pub clear_color: [f32; 4],
    /// Count of failed presents — 0 means every `grBufferSwap` succeeded.
    /// Exposed for diagnostics/self-test.
    pub present_errors: u32,
    #[cfg(feature = "vulkan")]
    pub backend: Option<vk::Backend>,
    /// TMU address selected by the last `grTexSource`.
    pub bound_texture: u32,
    /// Drawn instead of that texture, until the next `grTexSource`.
    pub picture: Option<UsedPicture>,
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Part of a picture that a program supplied, in place of a texture.
#[derive(Clone, Copy)]
pub struct UsedPicture {
    pub key: u32,
    /// From the texture's coordinates to the picture's: Glide's run from 0 to
    /// 256 along the longer side, whatever the size.
    pub scale: f32,
    pub offset: [f32; 2],
}

/// Pictures share the backend's textures with those at TMU addresses, and with
/// the variants of palettised ones.
#[cfg(feature = "vulkan")]
const PICTURES: u64 = 1 << 63;

/// A palettised texture freshly decoded and uploaded by
/// [`Context::bind_for_draw`], returned for diagnostics.
pub struct P8Uploaded {
    pub addr: u32,
    pub palette_id: u64,
    pub texture: texture::Texture,
}

#[cfg(feature = "vulkan")]
impl Context {
    /// `grTexSource`: remember the selection. Plain textures bind now;
    /// palettised ones are resolved at draw time ([`Context::bind_for_draw`]),
    /// because Glide's TMU applies its palette LUT when drawing and games
    /// (Unreal) upload a texture's palette *after* binding it. Returns false
    /// when a plain texture is unknown (the backend falls back to white).
    pub fn bind_texture(&mut self, addr: u32) -> bool {
        self.bound_texture = addr;
        self.picture = None;
        if self.textures.is_p8(addr) {
            return true;
        }
        match self.backend.as_mut() {
            Some(b) => b.set_texture(addr as u64),
            None => false,
        }
    }

    /// Keep a picture to draw with later, `detail` pixels per texel.
    pub fn add_picture(&mut self, key: u32, size: [u32; 2], detail: u32, rgba: &[u8]) -> bool {
        let key = PICTURES | u64::from(key);
        self.backend
            .as_mut()
            .is_some_and(|b| b.upload_picture(key, size, detail, rgba).is_ok())
    }

    pub fn remove_picture(&mut self, key: u32) {
        if self.picture.is_some_and(|picture| picture.key == key) {
            self.picture = None;
        }
        if let Some(b) = self.backend.as_mut() {
            b.release_texture(PICTURES | u64::from(key));
        }
    }

    /// Draw with a picture instead of the bound texture until another one is
    /// bound. The texture is the part of it from texel `at` on, and `size`
    /// texels along its longer side. Returns false, and changes nothing, if
    /// there is no such picture.
    pub fn use_picture(&mut self, key: u32, at: [u32; 2], size: u32) -> bool {
        let Some([width, height]) = self
            .backend
            .as_ref()
            .and_then(|b| b.texture_size(PICTURES | u64::from(key)))
        else {
            return false;
        };
        let whole = width.max(height).max(1) as f32;
        self.picture = Some(UsedPicture {
            key,
            scale: size as f32 / whole,
            offset: at.map(|at| at as f32 * 256.0 / whole),
        });
        true
    }

    /// Download of a `GR_TEXFMT_P_8` texture: keep its indices for draw-time
    /// decoding and drop the GPU variants of whatever was at `addr` before.
    pub fn download_p8(&mut self, addr: u32, width: u32, height: u32, indices: &[u8]) {
        let stale = self.textures.store_p8_source(addr, width, height, indices);
        if let Some(b) = self.backend.as_mut() {
            for key in stale {
                b.release_texture(key);
            }
        }
    }

    /// Forget any P8 data replaced by a non-palettised texture download.
    pub fn clear_p8(&mut self, addr: u32) {
        let stale = self.textures.remove_p8_source(addr);
        if let Some(b) = self.backend.as_mut() {
            for key in stale {
                b.release_texture(key);
            }
        }
    }

    /// Call before every draw: if the bound texture is palettised, bind the
    /// variant decoded against the palette live *now*, uploading it first if
    /// this (texture, palette) pair has no GPU copy yet.
    pub fn bind_for_draw(&mut self) -> Option<P8Uploaded> {
        let addr = self.bound_texture;
        let b = self.backend.as_mut()?;
        if let Some(picture) = self.picture {
            if b.set_texture(PICTURES | u64::from(picture.key)) {
                return None;
            }
            self.picture = None;
            b.set_texture(u64::from(addr));
        }
        let resolved = self.textures.p8_draw(addr)?;
        let palette_id = self.textures.palette_id();
        for key in resolved.release {
            b.release_texture(key);
        }
        let uploaded = if let Some(tex) = resolved.upload {
            if b.upload_texture(resolved.key, tex.width, tex.height, &tex.rgba)
                .is_err()
            {
                self.textures.forget_p8_variant(addr, palette_id);
                b.set_texture(resolved.key);
                return None;
            }
            Some(P8Uploaded {
                addr,
                palette_id,
                texture: tex,
            })
        } else {
            None
        };
        b.set_texture(resolved.key);
        uploaded
    }
}
