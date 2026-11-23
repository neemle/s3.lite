use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::domain::bucket_rules::replication;

// Compact when this many subfolders in a single folder (even top level).

#[derive(Debug, Clone, Default)]
pub struct ReplicationConfig {
    pub config: Option<replication::Config>,
    pub remotes: Option<admin_types::BucketTargets>,
}

impl ReplicationConfig {
pub fn empty(&self) -> bool {
        self.config.is_none()
    }

pub fn replicate(&self, options: &replication::ObjectOpts) -> bool {
        self.config.as_ref().unwrap().replicate(options)
    }
}
