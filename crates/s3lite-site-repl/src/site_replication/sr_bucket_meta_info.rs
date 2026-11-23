use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrBucketMetaInfo {
    pub sr_bucket_info: admin_types::SRBucketInfo,
    pub deployment_id: String,
}

impl std::ops::Deref for SrBucketMetaInfo {
    type Target = admin_types::SRBucketInfo;
    fn deref(&self) -> &Self::Target {
        &self.sr_bucket_info
    }
}
