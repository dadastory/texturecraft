use super::NeighbourhoodGpu;
use std::sync::mpsc;

#[derive(Default)]
pub(super) enum FilterCompileState {
    #[default]
    Empty,
    Compiling(mpsc::Receiver<Result<NeighbourhoodGpu, String>>, crate::compile_queue::Ticket),
    Ready(NeighbourhoodGpu),
    Failed(String),
}
