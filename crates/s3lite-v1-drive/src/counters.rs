//! The write and delete counters a drive keeps as extended attributes of its format record.

use crate::drive::{V1Drive, locked};
use s3lite_stored_model::{DriveCounters, SystemPlace};
use std::path::Path;

const WRITES: &str = "user.total_writes";
const DELETES: &str = "user.total_deletes";

impl V1Drive {
    /// A counter that is missing or malformed reads as 0.
    fn counter(&self, record: &Path, name: &str) -> u64 {
        let stored = self.files.attribute(record, name).ok().flatten();
        stored.and_then(|bytes| bytes.try_into().ok()).map_or(0, u64::from_le_bytes)
    }

    pub(crate) fn read_counters(&self) -> DriveCounters {
        let record = self.system(SystemPlace::FormatRecord);
        DriveCounters {
            writes: self.counter(&record, WRITES),
            deletes: self.counter(&record, DELETES),
        }
    }

    /// A counter that cannot be stored is left: it only advises which drives a listing asks.
    fn count(&self, name: &str, change: impl Fn(u64) -> u64) {
        let record = self.system(SystemPlace::FormatRecord);
        let _counting = locked(&self.counting);
        let value = change(self.counter(&record, name));
        let _ = self.files.set_attribute(&record, name, &value.to_le_bytes());
    }

    pub(crate) fn count_writes(&self, volume: &str, added: u64) {
        if added > 0 && self.counted(volume) {
            self.count(WRITES, |writes| writes.saturating_add(added));
        }
    }

    pub(crate) fn take_back_write(&self, volume: &str) {
        if self.counted(volume) {
            self.count(WRITES, |writes| writes.saturating_sub(1));
        }
    }

    pub(crate) fn count_deletes(&self, removed: u64) {
        if removed > 0 {
            self.count(DELETES, |deletes| deletes.saturating_add(removed));
        }
    }
}
