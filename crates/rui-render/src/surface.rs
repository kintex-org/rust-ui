//! External surface texture registry.
//!
//! Applications that render with the shared wgpu device can register their own
//! textures under a [`SurfaceId`](rui_core::scene::SurfaceId). The renderer looks up the registered texture
//! when it encounters a [`SceneItem::Surface`] and draws it through the image
//! pipeline with the requested rectangle, corner radii, and opacity.
//!
//! # Device and format requirements
//!
//! - The texture must be created with the **same device** as the renderer (see
//!   [`GpuContext::from_parts`](crate::context::GpuContext::from_parts)). wgpu
//!   validates this at bind-group creation; a texture from a different device
//!   is a programming error that wgpu rejects.
//! - The format must be a **filterable float format** (for example
//!   `Rgba8Unorm`, `Bgra8Unorm`, `Rgba16Float`). Depth, stencil, and compressed
//!   formats are rejected at registration.
//! - The usage flags must include `TEXTURE_BINDING`.
//!
//! # Color convention
//!
//! The UI blends in **sRGB space** with premultiplied alpha. The renderer
//! creates a non-sRGB view for sRGB texture formats, so the application should
//! write straight-alpha sRGB values into its texture. The sampler uses linear
//! filtering.
//!
//! # Synchronization
//!
//! The application renders into its texture using the same device and queue as
//! the renderer. wgpu guarantees that submissions on one queue execute in
//! order, so the application must submit its rendering commands before the
//! renderer submits the frame that displays the texture. The application
//! signals a new frame by requesting a redraw through the normal frame-request
//! mechanism (`TreeHandle::request_frame` or a signal change).
//!
//! # Resize and lifecycle
//!
//! When the viewport element resizes, the application creates a new texture at
//! the new size and calls [`WgpuRenderer::register_surface`](crate::WgpuRenderer::register_surface)
//! again with the same `SurfaceId`; the old texture is replaced. When the node
//! goes away, the application calls
//! [`WgpuRenderer::remove_surface`](crate::WgpuRenderer::remove_surface) to
//! release the texture.

use std::collections::HashMap;
use std::sync::Arc;

use rui_core::scene::SurfaceId;
use rui_core::traits::RenderError;
use wgpu::{BindGroup, TextureFormat, TextureUsages, TextureViewDescriptor};

use crate::pipelines::GpuLayouts;

/// Checks whether a texture format can be sampled with a filtering sampler.
///
/// Rejects depth/stencil formats, integer formats, 32-bit float formats (which
/// need the `FLOAT32_FILTERABLE` feature), and compressed formats. Everything
/// else (8/16-bit unorm, snorm, float, and 10/11-bit packed formats) is
/// filterable on all backends.
fn is_filterable_format(format: TextureFormat) -> bool {
    use TextureFormat::*;
    !matches!(
        format,
        Depth16Unorm
            | Depth24Plus
            | Depth24PlusStencil8
            | Depth32Float
            | Depth32FloatStencil8
            | Stencil8
            | R8Uint
            | R8Sint
            | R16Uint
            | R16Sint
            | R32Uint
            | R32Sint
            | Rg8Uint
            | Rg8Sint
            | Rg16Uint
            | Rg16Sint
            | Rg32Uint
            | Rg32Sint
            | Rgba8Uint
            | Rgba8Sint
            | Rgba16Uint
            | Rgba16Sint
            | Rgba32Uint
            | Rgba32Sint
            | R32Float
            | Rg32Float
            | Rgba32Float
    )
}

/// A registered external texture.
pub(crate) struct SurfaceEntry {
    /// Bind group for drawing this texture.
    pub bind_group: BindGroup,
    /// Physical width of the texture.
    pub width: u32,
    /// Physical height of the texture.
    pub height: u32,
    /// Frame index when this entry was last used.
    pub last_used: u64,
    /// Keeps the texture alive while registered.
    _texture: Arc<wgpu::Texture>,
}

/// Registry of external textures keyed by [`SurfaceId`](rui_core::scene::SurfaceId).
#[derive(Default)]
pub(crate) struct SurfaceRegistry {
    entries: HashMap<SurfaceId, SurfaceEntry>,
}

impl SurfaceRegistry {
    /// Registers an external texture under the given id.
    ///
    /// The texture is kept alive until it is replaced or removed. Returns the
    /// physical size of the registered texture.
    ///
    /// Returns an error when the format is not filterable or the usage flags
    /// do not include `TEXTURE_BINDING`.
    pub(crate) fn register(
        &mut self,
        id: SurfaceId,
        texture: Arc<wgpu::Texture>,
        device: &wgpu::Device,
        layouts: &GpuLayouts,
        sampler: &wgpu::Sampler,
        frame: u64,
    ) -> Result<(u32, u32), RenderError> {
        let format = texture.format();
        if !is_filterable_format(format) {
            return Err(RenderError::Other(format!(
                "surface texture format {format:?} is not filterable; use Rgba8Unorm or similar"
            )));
        }
        if !texture.usage().contains(TextureUsages::TEXTURE_BINDING) {
            return Err(RenderError::Other(String::from(
                "surface texture usage must include TEXTURE_BINDING",
            )));
        }
        let width = texture.width();
        let height = texture.height();
        // Create a non-sRGB view for sRGB-space blending, matching the
        // renderer's convention for image textures.
        let view_format = if format.has_srgb_suffix() {
            format.remove_srgb_suffix()
        } else {
            format
        };
        let view = texture.create_view(&TextureViewDescriptor {
            format: Some(view_format),
            ..Default::default()
        });
        let bind_group = layouts.texture_bind_group(device, &view, sampler);
        self.entries.insert(
            id,
            SurfaceEntry {
                bind_group,
                width,
                height,
                last_used: frame,
                _texture: texture,
            },
        );
        Ok((width, height))
    }

    /// Removes a registered texture.
    pub(crate) fn remove(&mut self, id: SurfaceId) -> bool {
        self.entries.remove(&id).is_some()
    }

    /// Returns the bind group and size for a registered texture.
    pub(crate) fn get(&mut self, id: SurfaceId, frame: u64) -> Option<(&BindGroup, u32, u32)> {
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.last_used = frame;
            return Some((&entry.bind_group, entry.width, entry.height));
        }
        None
    }

    /// Returns whether a texture is registered under `id`.
    pub(crate) fn contains(&self, id: SurfaceId) -> bool {
        self.entries.contains_key(&id)
    }

    /// Returns whether the entry for `id` stores the given texture.
    pub(crate) fn holds(&self, id: SurfaceId, texture: &Arc<wgpu::Texture>) -> bool {
        self.entries
            .get(&id)
            .is_some_and(|entry| Arc::ptr_eq(&entry._texture, texture))
    }

    /// Number of registered textures.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_starts_empty() {
        let registry = SurfaceRegistry::default();
        assert_eq!(registry.len(), 0);
        assert!(!registry.contains(SurfaceId(1)));
    }

    #[test]
    fn remove_missing_returns_false() {
        let mut registry = SurfaceRegistry::default();
        assert!(!registry.remove(SurfaceId(42)));
    }

    #[test]
    fn filterable_formats_are_accepted() {
        assert!(is_filterable_format(TextureFormat::Rgba8Unorm));
        assert!(is_filterable_format(TextureFormat::Rgba8UnormSrgb));
        assert!(is_filterable_format(TextureFormat::Bgra8Unorm));
        assert!(is_filterable_format(TextureFormat::Bgra8UnormSrgb));
        assert!(is_filterable_format(TextureFormat::R8Unorm));
        assert!(is_filterable_format(TextureFormat::Rgba16Float));
        assert!(is_filterable_format(TextureFormat::Rg11b10Ufloat));
        assert!(is_filterable_format(TextureFormat::Rgb10a2Unorm));
    }

    #[test]
    fn non_filterable_formats_are_rejected() {
        assert!(!is_filterable_format(TextureFormat::Depth32Float));
        assert!(!is_filterable_format(TextureFormat::Depth24Plus));
        assert!(!is_filterable_format(TextureFormat::Stencil8));
        assert!(!is_filterable_format(TextureFormat::R8Uint));
        assert!(!is_filterable_format(TextureFormat::Rgba8Uint));
        assert!(!is_filterable_format(TextureFormat::R32Float));
        assert!(!is_filterable_format(TextureFormat::Rgba32Float));
        assert!(!is_filterable_format(TextureFormat::R32Uint));
    }
}
