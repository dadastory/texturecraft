use texturecraft_geom::UvGBuffer;
use texturecraft_paint::{RasterCtx, Shape, StrokeCanvas, rasterize, rasterize_uv};

use crate::brush_device::{BrushTiles, DeviceStroke};
use crate::{EngineError, Result};

use super::{PaintPlacement, RecordedPaint, ReplayScene, replay_dabs::ReplayDabs};

/// Where a replay paints its dabs
pub(super) enum ReplayPainter {
    /// The brush device, with the tiles its dabs touched so far
    Device { stroke: Box<dyn DeviceStroke>, tiles: BrushTiles },
    /// The CPU, one dab at a time
    Cpu,
}

impl ReplayPainter {
    pub(super) fn paint(
        &mut self,
        paint: &RecordedPaint,
        canvas: &mut StrokeCanvas,
        gbuf: &UvGBuffer,
        scene: &ReplayScene<'_>,
        dabs: ReplayDabs<'_>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        match self {
            Self::Device { stroke, tiles } => {
                let touched = match dabs {
                    ReplayDabs::Uv(dabs) => stroke.append_uv(dabs),
                    ReplayDabs::World(dabs, _) => stroke.append_world(dabs, true),
                };
                tiles.extend(touched.map_err(device_failed)?);
            }
            Self::Cpu => {
                let library = paint.settings.library_alpha_image();
                let shape = Shape::new(paint.settings.alpha, None, library.as_deref(), paint.settings.alpha_params);
                match dabs {
                    ReplayDabs::Uv(dabs) => {
                        for dab in dabs {
                            if cancelled() {
                                break;
                            }

                            rasterize_uv(canvas, gbuf, shape, std::slice::from_ref(dab));
                        }
                    }
                    ReplayDabs::World(dabs, visibility) => {
                        let cached = visibility.ok_or_else(|| EngineError::Other("World paint visibility could not be recreated".into()))?;
                        let PaintPlacement::World { world } = &paint.placement else { return Ok(()) };
                        let context = RasterCtx {
                            mesh: scene.mesh,
                            bvh: &cached.bvh,
                            gbuf,
                            material: scene.material,
                            depth: Some(&cached.depth),
                            eye: world.view.camera.eye(),
                            backface_culling: paint.settings.backface_culling,
                            angle_fade: paint.settings.angle_fade,
                            shape,
                        };
                        for dab in dabs {
                            if cancelled() {
                                break;
                            }

                            rasterize(canvas, &context, std::slice::from_ref(dab));
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Read the device's coverage into `canvas` (the CPU painted into it directly)
    pub(super) fn finish(self, canvas: &mut StrokeCanvas) -> Result<()> {
        if let Self::Device { stroke, tiles } = self {
            let alpha = stroke.read_alpha(&tiles).map_err(device_failed)?;
            canvas.dirty = alpha.allocated().collect();
            canvas.alpha = alpha;
        }

        Ok(())
    }
}

pub(super) fn device_failed(error: String) -> EngineError {
    EngineError::Other(format!("The recorded strokes could not be repainted on the GPU: {error}"))
}
