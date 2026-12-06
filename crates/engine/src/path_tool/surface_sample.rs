use texturecraft_geom::glam::Vec2;
use texturecraft_paint::SurfaceHit;

/// A screen sample uses pointer picking, while a world sample keeps its surface or marks a gap.
pub(crate) enum SurfaceSample {
    Screen(Vec2),
    World(Option<SurfaceHit>),
}
