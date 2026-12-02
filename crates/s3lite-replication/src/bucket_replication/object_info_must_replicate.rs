use crate::*;
use crate::internal::bucket::replication;
use crate::bucket_replication::replication_replicate::get_must_replicate_options;
use crate::bucket_replication::must_replicate_options::MustReplicateOptions;

pub trait ObjectInfoMustReplicate {
    fn get_must_replicate_options(&self, op: replication::Type, options: &ObjectOptions) -> MustReplicateOptions;
}

impl ObjectInfoMustReplicate for ObjectInfo {
    fn get_must_replicate_options(&self, op: replication::Type, options: &ObjectOptions) -> MustReplicateOptions {
        get_must_replicate_options(&self.user_defined, &self.user_tags, self.replication_status.clone(), op, options)
    }
}
#[cfg(test)]
mod tests;
