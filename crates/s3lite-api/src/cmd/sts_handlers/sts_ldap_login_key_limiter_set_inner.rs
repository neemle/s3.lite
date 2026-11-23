use crate::prelude::*;
use s3lite_time::Timestamp;
use crate::cmd::sts_handlers::StsLDAPLoginKeyLimiter;

// fields guarded by stsLDAPLoginKeyLimiterSet.mu
pub(crate) struct StsLDAPLoginKeyLimiterSetInner {
    pub last_cleanup: Timestamp,
    pub entries: HashMap<String, StsLDAPLoginKeyLimiter>, // map[string]*stsLDAPLoginKeyLimiter
}
