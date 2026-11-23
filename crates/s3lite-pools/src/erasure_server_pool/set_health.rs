
// The drives of an erasure set that are online, and healing.
#[derive(Clone, Default)]
pub(super) struct SetHealth {
    pub(super) online: i32,
    pub(super) healing: i32,
}

impl SetHealth {
// Counts an online drive; returns 1 when it is healing.
    pub(super) fn add_drive(&mut self, healing: bool) -> i32 {
        self.online += 1;
        if !healing {
            return 0;
        }
        self.healing += 1;
        1
    }
}
