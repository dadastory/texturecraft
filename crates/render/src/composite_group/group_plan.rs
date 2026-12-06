use super::{Channel, Operation, channel_slot, is_group};

#[derive(Debug, Default)]
pub(in super::super) struct GroupPlan {
    pub(in super::super) depth: u32,
    pub(in super::super) channels: u32,
    pub(in super::super) words_per_level: u32,
    pub(super) markers: u64,
}

impl GroupPlan {
    pub(in super::super) fn finish(&mut self, operations: &[Operation]) {
        if self.depth == 0 {
            return;
        }

        for op in operations {
            if is_group(op) {
                self.markers += 1;
            } else if let Some(bit) = 1u32.checked_shl(op.ids[0]) {
                self.channels |= bit;
            }
        }

        // One word for the mask, then compact snapshots of the channels that can change
        self.words_per_level = 1 + Channel::ALL
            .iter()
            .take(Channel::SHADED_COUNT)
            .filter(|&&channel| self.channels & (1 << channel_slot(channel)) != 0)
            .map(|channel| channel.components() as u32)
            .sum::<u32>();
    }

    pub(in super::super) fn words(&self, pixels: u64) -> u64 {
        pixels * u64::from(self.depth) * u64::from(self.words_per_level)
    }

    pub(in super::super) fn work_per_pixel(&self) -> u64 {
        self.markers * u64::from(self.words_per_level)
    }
}
