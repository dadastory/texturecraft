use std::sync::Weak;

use texturecraft_compose::ImageRes;

/// Who owns uploaded aux view texels: a weak reference keeps the address from being reused while
/// the entry lives
pub(super) enum SourceOwner {
    Map(Weak<Vec<f32>>),
    Image(Weak<ImageRes>),
}

impl SourceOwner {
    pub(super) fn alive(&self) -> bool {
        match self {
            SourceOwner::Map(map) => map.strong_count() > 0,
            SourceOwner::Image(image) => image.strong_count() > 0,
        }
    }

    /// Whether both name the same owner
    pub(super) fn same(&self, other: &SourceOwner) -> bool {
        match (self, other) {
            (SourceOwner::Map(a), SourceOwner::Map(b)) => a.ptr_eq(b),
            (SourceOwner::Image(a), SourceOwner::Image(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}
