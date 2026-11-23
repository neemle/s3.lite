use crate::admin_types;
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;

#[derive(Clone, Debug, Default)]
pub struct SrBucketStatsSummary {
    pub sr_bucket_stats_summary: admin_types::SRBucketStatsSummary,
    pub meta: SrBucketMetaInfo,
}

impl std::ops::Deref for SrBucketStatsSummary {
    type Target = admin_types::SRBucketStatsSummary;
    fn deref(&self) -> &Self::Target {
        &self.sr_bucket_stats_summary
    }
}

impl std::ops::DerefMut for SrBucketStatsSummary {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.sr_bucket_stats_summary
    }
}
