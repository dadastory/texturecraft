use super::LayerId;

pub(in super::super) enum StackWork {
    Layer(LayerId, usize, u32),
    EndGroup(usize),
}
