use super::EffectHistogram;

pub enum PanelHistogram {
    Levels(EffectHistogram),
    Compare([Vec<u32>; 2]),
}
