use super::{Channel, LayerId};

/// What a thumbnail reads of its cut project ([`super::ThumbPlan`])
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbOutput {
    /// The enabled mask of `layer`, gray, opaque where the mesh covers the texture
    Mask(LayerId),
    /// The paint or fill layer's `channel` over nothing: straight value, coverage as alpha
    Flat(Channel),
    /// The folder's `channel` composited over the channel defaults, opaque where covered
    Composite(Channel),
}
