use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use crate::cmd::GLOBAL_DIR_SUFFIX_WITH_SLASH;
use std::collections::HashSet;

// The walk of one directory level: where it is, the entry to start from inside it, and the names that are directory
// objects (stored as `name__XLDIR__/`).
pub(super) struct DirectoryListing {
    pub(super) current: String,
    pub(super) forward: String,
    pub(super) dir_objects: HashSet<String>,
}

impl DirectoryListing {
pub(super) fn new(current: &str, forward: String) -> Self {
        // Avoid a bunch of cleanup when joining.
        Self { current: current.trim_matches('/').to_string(), forward, dir_objects: HashSet::new() }
    }

// What a listed directory name is kept as: a directory object without its suffix, else the name without the
    // slash (we do not know yet whether it is a folder or an object).
    pub(super) fn directory_entry(&mut self, entry: String) -> String {
        if let Some(object) = entry.strip_suffix(GLOBAL_DIR_SUFFIX_WITH_SLASH) {
            // Add without extension so it is sorted correctly.
            let object_dir = object.to_string() + SLASH_PATH_SEPARATOR;
            self.dir_objects.insert(object_dir.clone());
            return object_dir;
        }
        entry[..entry.len() - 1].to_string()
    }

// Conservative forwarding. Entries may be either objects or prefixes.
    pub(super) fn trim_forwarded(&self, entries: &mut Vec<String>) {
        if self.forward.is_empty() {
            return;
        }
        // The first name that is not before the marker; an emptied name (one that the walk dropped) is a prefix of any marker.
        let first = entries.iter().position(|entry| *entry >= self.forward || self.forward.starts_with(entry.as_str())).unwrap_or(0);
        entries.drain(..first);
    }
}
