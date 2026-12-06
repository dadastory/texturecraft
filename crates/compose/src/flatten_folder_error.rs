/// Why a folder can't be flattened
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlattenFolderError {
    NotAFolder,

    /// Its layers add up past what an image holds, which baking would clip
    ValueOutOfRange,
}
