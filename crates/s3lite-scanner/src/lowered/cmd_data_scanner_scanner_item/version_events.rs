use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use s3lite_bucket_rules::internal::bucket::lifecycle;

/// The lifecycle events of the versions of an object and what applying them did.
pub(crate) struct VersionEvents {
    pub versions: Vec<ObjectInfo>,
    pub options: Vec<lifecycle::ObjectOpts>,
    pub unversioned: bool,
    pub to_delete: Vec<ObjectToDelete>,
    pub noncurrent_events: Vec<lifecycle::Event>,
    pub cumulative_size: i64,
    pub remaining_versions: i64,
}

impl VersionEvents {
/// Noncurrent versions expiration. Returns the size that the version keeps in the accounting: none.
    pub(crate) fn expire_noncurrent(&mut self, index: usize, event: &lifecycle::Event) -> i64 {
        self.remaining_versions -= 1;
        let options = &self.options[index];
        self.to_delete.push(ObjectToDelete {
            object_v: ObjectV {
                object_name: options.name.clone(),
                version_id: options.version_id.clone(),
                ..Default::default()
            },
            ..Default::default()
        });
        self.noncurrent_events.push(event.clone());
        0
    }
}
