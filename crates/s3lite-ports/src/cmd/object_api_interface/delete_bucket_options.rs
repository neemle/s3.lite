use crate::cmd::engine_vocab::SRBucketDeleteOp;
use crate::cmd::object_api_interface::SrBucketDelete;

// DeleteBucketOptions provides options for DeleteBucket calls.
#[derive(Clone, Default)]
pub struct DeleteBucketOptions {
    pub no_lock: bool,              // does not lock the delete bucket call if set to 'true'
    pub no_recreate: bool,          // do not recreate bucket on delete failures
    pub force: bool,               // Force deletion
    pub sr_delete_op: SRBucketDeleteOp, // only when site replication is enabled
    pub sr_delete: Option<SrBucketDelete>, // the replicated delete this one carries out
}
