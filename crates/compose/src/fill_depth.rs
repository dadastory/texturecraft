use texturecraft_core::FillSymmetry;
use texturecraft_geom::{Mesh, glam::Vec3};

use crate::projector_depth::ProjectorDepth;
use crate::projector_view::ProjectorView;

pub(crate) type FillDepthKey = (ProjectorView, Option<(FillSymmetry, Vec3, f32)>);

/// Depth coverage in the original and optional symmetric views of one fill.
pub(crate) enum FillDepth {
    Single(ProjectorDepth),
    Copies(Box<[Option<ProjectorDepth>]>),
}

impl FillDepth {
    pub(crate) fn build(mesh: &Mesh, (view, symmetry): FillDepthKey) -> Option<Self> {
        let Some((symmetry, center, radius)) = symmetry else {
            return ProjectorDepth::build(view, mesh).map(Self::Single);
        };

        // Share one grid's storage across the copy views
        let maps: Box<_> = ProjectorDepth::build_copies(view, mesh, &symmetry, center, radius).into_boxed_slice();

        maps.iter().any(Option::is_some).then_some(Self::Copies(maps))
    }

    /// The bytes its grids hold
    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Single(depth) => depth.bytes(),
            Self::Copies(maps) => maps.iter().flatten().map(ProjectorDepth::bytes).fold(0, usize::saturating_add),
        }
    }

    /// Read coverage at the point already transformed into the selected copy's space.
    pub(crate) fn cover(&self, copy_index: usize, position: Vec3, hardness: f32) -> f32 {
        let depth = match self {
            Self::Single(depth) => Some(depth),
            Self::Copies(maps) => maps.get(copy_index).and_then(Option::as_ref),
        };

        depth.map_or(1.0, |depth| depth.cover(position, hardness))
    }
}
