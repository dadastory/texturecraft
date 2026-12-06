use super::{PreparedMaterial, mpsc};

pub(super) enum WarmProgram {
    Queued,
    Building(mpsc::Receiver<Option<PreparedMaterial>>),
    Prepared(PreparedMaterial),
    Unsupported,
}
