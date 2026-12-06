/// What reading one file a mesh references gave.
#[derive(Clone, Debug, PartialEq)]
pub enum MeshReference {
    Read(Vec<u8>),
    /// Missing, or not a file it can read.
    Missing,
    /// It exists but reading it failed (it changed while it was read, not enough memory, an I/O
    /// error): the cause, for the warning.
    Failed(String),
    /// It leads outside the mesh's folder (through a link), so it was not read.
    Outside,
}

impl MeshReference {
    pub fn into_bytes(self) -> Option<Vec<u8>> {
        match self {
            MeshReference::Read(bytes) => Some(bytes),
            MeshReference::Missing | MeshReference::Failed(_) | MeshReference::Outside => None,
        }
    }
}
