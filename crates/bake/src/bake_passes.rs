mod bake_window;
mod geometry;

use crate::tracing::Tracer;
use crate::{BakeError, BakeOutput, BakeRequest, Progress, RegionBake};
pub(crate) use bake_window::BakeWindow;
use geometry::Geometry;
use std::sync::atomic::Ordering::Relaxed;
use texturecraft_core::{BakeSettings, BakedMap};

pub struct BakePasses<'a> {
    request: BakeRequest<'a>,
    geometry: Option<Geometry<'a>>,
}

impl<'a> BakePasses<'a> {
    pub fn new(request: BakeRequest<'a>) -> Self {
        Self { request, geometry: None }
    }

    /// Bake one selected map, including the CPU fallback used by a normal bake.
    pub fn bake_map(
        &mut self,
        map: BakedMap,
        progress: &Progress,
        excluded_tiles: &[(u32, u32)],
        tracer: Option<&dyn Tracer>,
    ) -> Result<BakeOutput, BakeError> {
        self.bake_map_in(map, progress, excluded_tiles, None, tracer)
    }

    pub fn bake_map_in(
        &mut self,
        map: BakedMap,
        progress: &Progress,
        excluded_tiles: &[(u32, u32)],
        region: Option<RegionBake>,
        tracer: Option<&dyn Tracer>,
    ) -> Result<BakeOutput, BakeError> {
        let mut settings = self.request.settings.clone();
        settings.maps.select([map]);

        self.run(&settings, progress, excluded_tiles, region, tracer, super::STRIP_TEXELS)
    }

    fn prepare(&mut self, excluded_tiles: &[(u32, u32)]) -> Result<&Geometry<'a>, BakeError> {
        // Each pass borrows the same immutable meshes and cage paint
        if self.geometry.is_none() {
            super::validate_geometry(&self.request)?;
        }

        let (columns, rows) = self.request.tiles;
        if excluded_tiles.iter().any(|&(column, row)| column >= columns || row >= rows) {
            return Err(BakeError::Invalid("excluded UV tile lies outside the bake atlas".into()));
        }

        match self.geometry {
            Some(ref geometry) => Ok(geometry),
            None => Ok(self.geometry.insert(Geometry::new(&self.request)?)),
        }
    }

    /// Yield finished maps in order and retain the scene only for this immutable request.
    pub fn maps_in<'work>(
        &'work mut self,
        progress: &'work Progress,
        excluded_tiles: &'work [(u32, u32)],
        region: Option<RegionBake<'work>>,
        tracer: Option<&'work dyn Tracer>,
    ) -> Result<impl Iterator<Item = (BakedMap, Result<BakeOutput, BakeError>)> + 'work, BakeError> {
        let original = self.request;
        let mut maps = original.settings.maps.enabled().peekable();
        let mut initial = original.settings.clone();
        if let Some(&first) = maps.peek() {
            initial.maps.select([first]);
        }

        validate_pass(&BakeRequest { settings: &initial, ..original }, progress)?;
        let geometry = self.prepare(excluded_tiles)?;
        let window = BakeWindow { excluded_tiles, region, strip_texels: super::STRIP_TEXELS };
        let mut scene = None;

        Ok(maps.map(move |map| {
            let mut settings = original.settings.clone();
            settings.maps.select([map]);
            let request = BakeRequest { settings: &settings, ..original };
            let result = validate_pass(&request, progress).and_then(|()| geometry.bake(&request, progress, window, tracer, &mut scene));
            (map, result)
        }))
    }

    pub(super) fn run(
        &mut self,
        settings: &BakeSettings,
        progress: &Progress,
        excluded_tiles: &[(u32, u32)],
        region: Option<RegionBake>,
        tracer: Option<&dyn Tracer>,
        strip_texels: usize,
    ) -> Result<BakeOutput, BakeError> {
        let request = BakeRequest { settings, ..self.request };
        validate_pass(&request, progress)?;
        let geometry = self.prepare(excluded_tiles)?;

        geometry.bake(&request, progress, BakeWindow { excluded_tiles, region, strip_texels }, tracer, &mut None)
    }
}

fn validate_pass(request: &BakeRequest, progress: &Progress) -> Result<(), BakeError> {
    if progress.cancel.load(Relaxed) {
        return Err(BakeError::Cancelled);
    }

    super::validate_settings(request)
}
