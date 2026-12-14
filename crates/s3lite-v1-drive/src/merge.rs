//! A metadata update adds to what a version holds; it takes nothing away.

use crate::drive::V1Drive;
use crate::errors::from_metadata;
use s3lite_stored_model::{DriveError, Entries, Version};

/// Gives the entries of `held` the values of `more`; a key that is not there is added.
fn add_entries(held: &mut Option<Entries>, more: Option<Entries>, same: impl Fn(&[u8], &[u8]) -> bool) {
    let Some(more) = more else {
        return;
    };
    let held = held.get_or_insert_default();
    for (key, value) in more {
        match held.iter_mut().find(|(other, _)| same(other, &key)) {
            Some(entry) => entry.1 = value,
            None => held.push((key, value)),
        }
    }
}

impl V1Drive {
    /// Internal keys are the same when the rest of them is, under whatever spelling.
    fn same_system_key(&self, stored: &[u8], new: &[u8]) -> bool {
        let layout = &self.formats.layout;
        let rest = |key| std::str::from_utf8(key).ok().and_then(|key| layout.internal_name(key));
        match (rest(stored), rest(new)) {
            (Some(stored), Some(new)) => stored.eq_ignore_ascii_case(new),
            _ => stored == new,
        }
    }

    /// The stored version with the metadata of the update, and its time if it names one.
    pub(crate) fn merged(&self, old: &Version, update: Version) -> Result<Version, DriveError> {
        let same = |stored: &[u8], new: &[u8]| self.same_system_key(stored, new);
        match (old.clone(), update) {
            (Version::Object(mut held), Version::Object(update)) => {
                add_entries(&mut held.system, update.system, same);
                add_entries(&mut held.user, update.user, |stored, new| stored == new);
                if update.modified_ns > 0 {
                    held.modified_ns = update.modified_ns;
                }
                Ok(Version::Object(held))
            }
            (Version::DeleteMarker(mut held), Version::DeleteMarker(update)) => {
                add_entries(&mut held.system, update.system, same);
                if update.modified_ns > 0 {
                    held.modified_ns = update.modified_ns;
                }
                Ok(Version::DeleteMarker(held))
            }
            (Version::Unreadable(held), _) => Err(from_metadata(held.reason)),
            _ => Err(DriveError::FileCorrupt),
        }
    }
}
