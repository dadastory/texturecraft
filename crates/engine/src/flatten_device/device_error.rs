/// Why a device did not flatten
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceError {
    /// No usable GPU (no adapter, or one the compositor refuses): the CPU flattens instead
    Unavailable(String),
    /// The GPU cannot flatten this layer or failed: the flatten stops with this reason
    Failed(String),
}
