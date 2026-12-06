use super::{MaterialPriority, Vec2};

pub(in super::super) struct WarmDemand<'a> {
    pub(in super::super) priority: &'a MaterialPriority,
    pub(in super::super) visible_uv: Option<[Vec2; 2]>,
    pub(in super::super) foreground_idle: bool,
    pub(in super::super) frame_has_time: bool,
    pub(in super::super) paused: bool,
}
