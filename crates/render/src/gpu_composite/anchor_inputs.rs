use super::{BTreeMap, Channel, LayerId};

#[derive(Default)]
pub(super) struct AnchorInputs {
    pub(super) visible: BTreeMap<LayerId, (u32, bool)>,
    pub(super) reads: Vec<(u32, Channel)>,
    pub(super) draw_ranges: Vec<std::ops::Range<u32>>,
    pub(super) next: u32,
}

impl AnchorInputs {
    pub(super) fn publish(&mut self, id: LayerId, mask: bool) -> u32 {
        let publish = self.next;
        self.next += 1;
        self.visible.insert(id, (publish, mask));
        publish
    }

    pub(super) fn read(&mut self, id: LayerId, channel: Channel) -> (u32, bool) {
        let Some(&(publish, mask)) = self.visible.get(&id) else { return (0, false) };
        let channel = if mask { Channel::BaseColor } else { channel };
        let read = (publish, channel);
        let index = self.reads.iter().position(|existing| *existing == read).unwrap_or_else(|| {
            let index = self.reads.len();
            self.reads.push(read);
            index
        });
        (index as u32 + 1, mask)
    }
}
