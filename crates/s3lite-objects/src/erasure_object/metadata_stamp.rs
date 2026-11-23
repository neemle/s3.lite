use crate::*;
use crate::prelude::HashMap;
use s3lite_time::Timestamp;

// What every valid per-disk xl.meta of a copied object is stamped with.
pub(super) struct MetadataStamp {
    pub(super) mod_time: Timestamp,
    pub(super) version_id: String,
    pub(super) metadata: HashMap<String, String>,
    pub(super) inline_data: bool,
    pub(super) free_version_id: String,
    pub(super) free_version_marker: bool,
}

impl MetadataStamp {
// Stamps the template file info and records what the per-disk copies have to preserve.
    pub(super) fn new(file_info: &mut FileInfo, mod_time: Timestamp, version_id: &str, metadata: &HashMap<String, String>) -> Self {
        file_info.version_id = version_id.to_string(); // set any new versionID we might have created
        file_info.mod_time = mod_time; // set modTime for the new versionID
        // check inline before overwriting metadata.
        let inline_data = file_info.inline_data();
        file_info.metadata = metadata.clone();
        MetadataStamp {
            mod_time,
            version_id: version_id.to_string(),
            metadata: metadata.clone(),
            inline_data,
            free_version_id: file_info.tier_free_version_id(),
            free_version_marker: file_info.tier_free_version(),
        }
    }

pub(super) fn apply(&self, file_info: &mut FileInfo) {
        file_info.mod_time = self.mod_time;
        file_info.version_id = self.version_id.clone();
        if !file_info.inline_data() {
            // If the data is not inlined, we may end up incorrectly
            // inlining the data here, that leads to an inconsistent
            // situation where some objects are were not inlined
            // were now inlined, make sure to `nil` the Data such
            // that xl.meta is written as expected.
            file_info.data = None;
        }
        file_info.metadata = self.metadata.clone();
        // Preserve existing values
        if self.inline_data {
            file_info.set_inline_data();
        }
        if !self.free_version_id.is_empty() {
            file_info.set_tier_free_version_id(&self.free_version_id);
        }
        if self.free_version_marker {
            file_info.set_tier_free_version();
        }
    }
}
