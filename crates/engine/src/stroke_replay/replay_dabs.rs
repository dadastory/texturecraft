use texturecraft_paint::{Stamp, UvStamp};

use super::ReplayVisibility;

/// The dabs a recorded stroke repaints: texture-space dabs, or world dabs seen from its view
pub(super) enum ReplayDabs<'a> {
    Uv(&'a [UvStamp]),
    World(&'a [Stamp], Option<&'a ReplayVisibility>),
}
