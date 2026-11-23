use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use crate::erasure_server_pool_consistency::error_object::{changed_metadata, merged_pool_object_info, replace_object_lock_metadata};

// MetadataChange is what a metadata update changes in the raw write map of every copy of an object.
pub(super) struct MetadataChange {
    pub(super) version_id: String,
    pub(super) changes: HashMap<String, String>,
    pub(super) tags: String,
    pub(super) lock_state: ObjectLockState,
    pub(super) tagging_timestamp: Option<String>,
}

impl MetadataChange {
// Runs the metadata callback of the options against the merged copies and records how it changed them.
    pub(super) async fn evaluate(copies: &[PoolObjInfo], options: &ObjectOptions) -> Result<MetadataChange> {
        let mut updated = merged_pool_object_info(copies);
        let before = updated.user_defined.clone();
        if let Some(callback) = &options.eval_metadata_fn {
            let (evaluated, _, err) = (callback)(std::mem::take(&mut updated), None).await;
            updated = evaluated;
            if let Some(err) = err {
                return Err(err);
            }
        }
        let changes = changed_metadata(&before, &updated.user_defined);
        // Metadata callbacks may explicitly replace tags in the raw write map.
        // Otherwise retain the merged value from the ObjectInfo read model.
        let tags = match updated.user_defined.get(xhttp::AMZ_OBJECT_TAGGING) {
            Some(tags) => tags.clone(),
            None => updated.user_tags.clone(),
        };
        Ok(MetadataChange {
            version_id: migration_version_key(&updated.version_id),
            changes,
            tags,
            lock_state: stored_object_lock_state(&updated.user_defined),
            tagging_timestamp: updated.user_defined.get(&tagging_timestamp_key()).cloned(),
        })
    }

pub(super) fn apply(&self, object_info: &mut ObjectInfo) {
        for (key, value) in &self.changes {
            object_info.user_defined.insert(key.clone(), value.clone());
        }
        replace_object_lock_metadata(&mut object_info.user_defined, &self.lock_state);
        // Reassemble the tag value and its ordering timestamp for storage.
        if !self.tags.is_empty() || !object_info.user_tags.is_empty() {
            object_info.user_defined.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), self.tags.clone());
        }
        let key = tagging_timestamp_key();
        if self.tagging_timestamp.is_some() || object_info.user_defined.get(&key).is_some_and(|value| !value.is_empty()) {
            object_info.user_defined.insert(key, self.tagging_timestamp.clone().unwrap_or_default());
        }
    }
}
