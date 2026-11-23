use s3lite_time::Timestamp;

// It is an optimization of the durable records, never a reason to delete them.
// This index is rebuilt by the existing IAM loaders and updated by successful
// storage operations. It avoids a second full IAM walk during every heal pass.
// It is an optimization of the durable records, never a reason to delete them.
// The index contains no secrets or grants.
#[derive(Debug, Clone, Default)]
pub struct IamParentRevision {
    pub deleted: bool,
    pub before: Timestamp,
}
