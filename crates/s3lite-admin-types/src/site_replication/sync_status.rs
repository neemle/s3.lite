use crate::SyncStatus;

impl SyncStatus {
// Empty returns true if no sync status was set.
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }
}
