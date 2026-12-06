//! Why a GPU device did not do the work the engine handed it.

use std::fmt;

/// A refusal sends the work to the CPU; a device error is shown and nothing is computed on the CPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuFailure {
    /// The device cannot take this work (an adapter limit or an input it does not support)
    Refused(String),
    /// The GPU reported an error, after the device's one retry when it ran out of memory
    Device(String),
}

impl fmt::Display for GpuFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GpuFailure::Refused(reason) | GpuFailure::Device(reason) => f.write_str(reason),
        }
    }
}
