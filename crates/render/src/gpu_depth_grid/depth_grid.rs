use std::sync::{Arc, OnceLock, Weak};

use texturecraft_compose::fill_copy::FillCopy;
use texturecraft_compose::projector_depth::{BIAS, FADE, GridSetup, MAX_SLOPE_BIAS};
use texturecraft_compose::projector_view::ProjectorView;
use texturecraft_geom::Mesh;

use super::{ENTRY_WORDS, GridJob, RawPlane, missing_entry};

/// A cached atlas plane description. Packed geometry belongs to a single upload.
#[derive(Debug)]
pub(crate) struct DepthGrid {
    pub(crate) mesh: Weak<Mesh>,
    view: ProjectorView,
    copy: Option<FillCopy>,
    pub(super) side: u32,
    pub(crate) identity: Arc<Vec<f32>>,
    directory: OnceLock<[u32; ENTRY_WORDS]>,
}

impl DepthGrid {
    pub(super) fn new(view: ProjectorView, mesh: &Arc<Mesh>, copy: Option<FillCopy>, side: usize) -> Option<Arc<Self>> {
        // Omit invisible copies before reserving space in the atlas
        let visible = mesh.positions.iter().any(|&point| view.local(copy.map_or(point, |copy| copy.point(point))).is_some());
        visible.then(|| Arc::new(Self { mesh: Arc::downgrade(mesh), view, copy, side: side as u32, identity: Arc::default(), directory: OnceLock::new() }))
    }

    pub(crate) fn plane(self: &Arc<Self>) -> RawPlane {
        RawPlane { size: [self.side * 3, self.side], texels: self.identity.clone(), raster: Some(self.clone()) }
    }

    /// Pack one plane on an atlas miss. The directory survives while later programs reuse the atlas.
    pub(crate) fn pack(&self) -> Result<GridJob, &'static str> {
        let mesh = self.mesh.upgrade().ok_or("The projector mesh is no longer available.")?;
        let setup = GridSetup::new(self.view, &mesh, self.copy, self.side as usize).ok_or("The projector sees no surface.")?;
        self.directory.get_or_init(|| {
            [
                u32::MAX,
                setup.origin.x.to_bits(),
                setup.origin.y.to_bits(),
                setup.cell.x.to_bits(),
                setup.cell.y.to_bits(),
                self.side,
                setup.nearness_unit.to_bits(),
                BIAS.to_bits(),
                MAX_SLOPE_BIAS.to_bits(),
                FADE.to_bits(),
            ]
        });

        Ok(GridJob::new(&setup, &mesh))
    }

    /// Directory words for a plane that the atlas has rasterized.
    pub(crate) fn entry(&self, plane: u32) -> [u32; ENTRY_WORDS] {
        let Some(mut entry) = self.directory.get().copied() else { return missing_entry() };

        entry[0] = plane;
        entry
    }
}
