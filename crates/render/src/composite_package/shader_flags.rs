use super::{CompositeProgram, brush, fill_projection, lighting, point, stack, udim};

/// Which package WGSL files a program compiles in full; the others compile as stubs so that
/// Mesa does not inline unused code (gpu_composite_pipelines.rs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in super::super) struct ShaderFlags {
    pub(super) projection: bool,
    pub(super) projection_uv_images: bool,
    pub(super) point: bool,
    pub(super) stack: bool,
    pub(super) lighting: bool,
    pub(super) brush: bool,
    pub(super) udim: bool,
}

impl ShaderFlags {
    pub(in super::super) fn of(program: &CompositeProgram) -> Self {
        Self {
            projection: fill_projection::uses_shader(program),
            projection_uv_images: fill_projection::uses_only_uv_images(program),
            point: point::uses_shader(program),
            stack: stack::uses_shader(program),
            lighting: lighting::uses_shader(program),
            brush: brush::uses_shader(program),
            udim: udim::uses_shader(program),
        }
    }

    /// These flags with the full brush package (a live clone or smudge stroke's variant)
    pub(in super::super) fn with_brush(self) -> Self {
        Self { brush: true, ..self }
    }

    /// Whether the full projection package is compiled in with more than UV images, which keeps
    /// a second pattern-library call for its symmetry copies.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in super::super) fn projects_beyond_uv_images(self) -> bool {
        self.projection && !self.projection_uv_images
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in super::super) const ALL: Self =
        Self { projection: true, projection_uv_images: false, point: true, stack: true, lighting: true, brush: true, udim: true };
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in super::super) const UV_IMAGES_ONLY: Self = Self { projection: true, projection_uv_images: true, ..Self::NONE };
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) const NONE: Self =
        Self { projection: false, projection_uv_images: false, point: false, stack: false, lighting: false, brush: false, udim: false };
    /// Each package's file in full, the others as stubs.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in super::super) const EACH: [Self; 6] = [
        Self { projection: true, ..Self::NONE },
        Self { point: true, ..Self::NONE },
        Self { stack: true, ..Self::NONE },
        Self { lighting: true, ..Self::NONE },
        Self { brush: true, ..Self::NONE },
        Self { udim: true, ..Self::NONE },
    ];
}
