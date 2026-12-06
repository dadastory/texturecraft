//! A renderer can composite small material pictures (shelf and orb previews, layer thumbnails,
//! the material overview) on the GPU without the engine depending on wgpu.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use texturecraft_compose::{BakedMaps, DisplayKind, ImageStore, PixelStore, ThumbImage, ThumbOutput};
use texturecraft_core::Project;
use texturecraft_geom::{Mesh, UvGBuffer};
use texturecraft_texel::srgb_to_linear;

use crate::gpu_failure::GpuFailure;
use crate::preview::Sample;

mod composite_job;
pub use composite_job::CompositeJob;

/// The display maps' size and each map's bytes
pub type DisplayMaps = ((u32, u32), Vec<Vec<u8>>);

pub trait CompositeDevice: Send + Sync {
    /// Count a small effect-input preview into 64 bins, keeping the pixels on the device.
    fn histogram(&self, _job: &CompositeJob, _output: ThumbOutput) -> Result<texturecraft_compose::EffectHistogram, GpuFailure> {
        Err(GpuFailure::Refused("this device has no histogram pass".into()))
    }

    /// The display maps `kinds` of `job` and their size (the set's size halved by the job's
    /// shift, or more where the device's textures cannot hold it), row-major and packed as
    /// [`texturecraft_compose::tile_bytes`] packs them. A refusal composites on the CPU; a
    /// device error is returned to the caller, not redone on the CPU.
    fn display_maps(&self, job: &CompositeJob, kinds: &[DisplayKind]) -> Result<DisplayMaps, GpuFailure>;

    /// The layer thumbnail `output` of `job` (whose project is cut to the layer,
    /// [`texturecraft_compose::ThumbPlan`]) at the job's display size, encoded as the CPU
    /// thumbnails are ([`ThumbImage`]). Refusals and errors as in [`Self::display_maps`].
    fn thumbnail(&self, job: &CompositeJob, output: ThumbOutput) -> Result<ThumbImage, GpuFailure>;
}

/// The material values at `texels` composited by `device`: None without a device or when it
/// refuses the material (the caller composites on the CPU); its error when it reports one.
/// Values come from the 8-bit display maps; roughness is the displayed one (1 − glossiness on
/// specular/glossiness sets). Maps smaller than the set (a device whose textures cannot hold it)
/// are read at the matching texel.
pub(crate) fn samples(
    device: Option<&dyn CompositeDevice>,
    job: &CompositeJob,
    texels: impl Iterator<Item = (u32, u32)>,
) -> Result<Option<Vec<Sample>>, String> {
    let Some(device) = device else { return Ok(None) };
    let set = (job.gbuf.width, job.gbuf.height);
    let (size, maps) = match device.display_maps(job, &[DisplayKind::BaseColor, DisplayKind::Orm, DisplayKind::Height]) {
        Ok((size, _)) if size.0 == 0 || size.1 == 0 || size.0 > set.0 || size.1 > set.1 => {
            return Err("the GPU returned display maps of the wrong size".into());
        }
        Ok(answer) => answer,
        Err(GpuFailure::Refused(_)) => return Ok(None),
        Err(GpuFailure::Device(error)) => return Err(error),
    };
    let width = size.0 as usize;
    let texels_in_set = width * size.1 as usize;
    let [base, orm, height] = maps.as_slice() else { return Err("the GPU returned the wrong display maps".into()) };
    if base.len() != texels_in_set * 4 || orm.len() != texels_in_set * 4 || height.len() != texels_in_set * 8 {
        return Err("the GPU returned display maps of the wrong size".into());
    }

    let byte = |map: &[u8], texel: usize, k: usize| map.get(texel * 4 + k).map_or(0.0, |&value| f32::from(value) / 255.0);
    let samples = texels
        .map(|(x, y)| {
            let (x, y) = (u64::from(x) * u64::from(size.0) / u64::from(set.0), u64::from(y) * u64::from(size.1) / u64::from(set.1));
            let texel = y as usize * width + x as usize;
            let height = height.get(texel * 8..texel * 8 + 2).map_or(0.0, |h| half::f16::from_le_bytes([h[0], h[1]]).to_f32());
            Sample { base: [0, 1, 2].map(|k| srgb_to_linear(byte(base, texel, k))), metallic: byte(orm, texel, 2), roughness: byte(orm, texel, 1), height }
        })
        .collect();
    Ok(Some(samples))
}

#[cfg(test)]
mod tests {
    mod fake_device;
    use fake_device::FakeDevice;

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::orb_preview::OrbPreview;

    fn device(failure: Option<GpuFailure>) -> FakeDevice {
        FakeDevice { failure, composites: AtomicUsize::new(0), reduced: 0, cancel_on_failure: false }
    }

    /// The material overview composites on the device at the overview's step; a device error is
    /// returned without a CPU overview, a refusal composites on the CPU
    #[test]
    fn the_material_overview_composites_on_the_device() {
        let session = crate::Session::new_project("overview", texturecraft_geom::primitives::plane(1.0, 1), "builtin:plane", None, 1024).unwrap();
        let snapshot = session.overview_snapshot(0, 128).unwrap();

        let fake = device(None);
        let overview = snapshot.render(Some(&fake), None).unwrap();
        assert_eq!(overview.size, (128, 128));
        assert!(
            fake.composites.load(Ordering::Relaxed) == 1
                && overview.maps.iter().any(|(kind, map)| *kind == DisplayKind::BaseColor && map[..4] == [188, 188, 188, 255])
        );

        let error = GpuFailure::Device("The GPU reported an error in a test".into());
        assert_eq!(snapshot.render(Some(&device(Some(error.clone()))), None).err(), Some(error.to_string()));
        let refused = snapshot.render(Some(&device(Some(GpuFailure::Refused("a test refusal".into())))), None).unwrap();
        let on_cpu = session.material_overview(0, 128).unwrap();
        assert_eq!((refused.size, refused.maps), (on_cpu.size, on_cpu.maps));

        // A cancelled overview composites nowhere, the CPU included
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        assert_eq!(snapshot.render(None, Some(&cancelled)).err().as_deref(), Some("the overview was cancelled"));
    }

    /// A device whose textures cannot hold the set returns smaller maps: the preview reads each
    /// texel's value from the matching texel instead of failing
    #[test]
    fn a_preview_reads_reduced_display_maps() {
        let reduced = FakeDevice { reduced: 1, ..device(None) };
        let filter = crate::preview::filter("levels", 8, Some(&reduced)).unwrap().unwrap();
        let samples: Vec<_> = filter.iter().flatten().copied().collect();
        assert!(!samples.is_empty() && samples.iter().all(|sample| sample.metallic == 1.0 && sample.height == 0.25), "{samples:?}");
    }

    #[test]
    fn a_cancelled_shelf_filter_without_a_device_returns_an_error() {
        let cancelled = std::sync::atomic::AtomicBool::new(true);

        let result = crate::preview::filter_with_cancel("levels", 8, None, Some(&cancelled));

        assert_eq!(result.unwrap_err(), "the preview was cancelled");
    }

    #[test]
    fn a_shelf_filter_cancelled_during_device_refusal_returns_an_error() {
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let refusing = FakeDevice { cancel_on_failure: true, ..device(Some(GpuFailure::Refused("a test refusal".into()))) };

        let result = crate::preview::filter_with_cancel("levels", 8, Some(&refusing), Some(&cancelled));

        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(result.unwrap_err(), "the preview was cancelled");
    }

    /// The shelf's filter preview and the orb's material preview take their values from the device
    #[test]
    fn material_previews_composite_on_the_device() {
        let fake = device(None);
        let filter = crate::preview::filter("levels", 8, Some(&fake)).unwrap().unwrap();
        let mut orb = OrbPreview::new().unwrap();
        orb.set_composite_device(Some(Arc::new(device(None))));
        let material = orb.material("steel_painted_worn", 8).unwrap().unwrap();

        let samples = filter.iter().flatten().copied().chain(material.iter().flatten().map(|pixel| pixel.sample));
        let mut seen = 0;
        for sample in samples {
            assert!((sample.base[0] - srgb_to_linear(188.0 / 255.0)).abs() < 1e-5 && sample.metallic == 1.0 && sample.roughness == 0.0, "{sample:?}");
            assert_eq!(sample.height, 0.25);
            seen += 1;
        }
        assert!(seen > 0 && fake.composites.load(Ordering::Relaxed) == 1);
    }

    /// A device error is returned, not composited on the CPU; a refusal composites on the CPU
    #[test]
    fn a_device_error_fails_the_preview_and_a_refusal_composites_on_the_cpu() {
        let error = GpuFailure::Device("The GPU reported an error in a test".into());
        assert_eq!(crate::preview::filter("levels", 8, Some(&device(Some(error.clone())))).unwrap_err(), error.to_string());
        let mut orb = OrbPreview::new().unwrap();
        orb.set_composite_device(Some(Arc::new(device(Some(error.clone())))));
        assert_eq!(orb.material("steel", 8).unwrap_err(), error.to_string());

        let refused = device(Some(GpuFailure::Refused("a test refusal".into())));
        assert_eq!(crate::preview::filter("levels", 8, Some(&refused)).unwrap(), crate::preview::filter("levels", 8, None).unwrap());
        orb.set_composite_device(Some(Arc::new(device(Some(GpuFailure::Refused("a test refusal".into()))))));
        let on_cpu = orb.material("steel", 8).unwrap();
        orb.set_composite_device(None);
        assert_eq!(on_cpu, orb.material("steel", 8).unwrap());
    }
}
