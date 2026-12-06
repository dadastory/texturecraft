use std::collections::TryReserveError;

/// Why a padding map could not be built
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DilationError {
    /// The map has more texels than the 32-bit source indices can address
    TooManyTexels { width: u32, height: u32 },
    /// The allocator refused the map or its working queues
    OutOfMemory(TryReserveError),
}

impl std::fmt::Display for DilationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DilationError::TooManyTexels { width, height } => write!(f, "a {width} x {height} map has more texels than padding can address"),
            DilationError::OutOfMemory(error) => write!(f, "not enough memory to pad the map: {error}"),
        }
    }
}

impl std::error::Error for DilationError {}
