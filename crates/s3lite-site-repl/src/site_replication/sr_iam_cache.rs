use crate::admin_types;
use s3lite_time::Timestamp;

/// cache of IAM info fetched in last SiteReplicationMetaInfo call
/// NOTE: the embedded sync.RWMutex of the Go struct is the RwLock wrapping this struct in SiteReplicationSys.iamMetaCache
#[derive(Clone, Debug, Default)]
pub struct SrIAMCache {
    pub last_update: Timestamp,
    pub sr_iam_info: admin_types::SRInfo, // caches IAM info
}
