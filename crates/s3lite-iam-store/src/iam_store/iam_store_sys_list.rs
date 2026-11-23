use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::PolicyDoc;
use crate::iam_store::iam_format_policy_cache::policy_docs_matching_bucket;
use crate::iam_store::iam_store_sys::IAMStoreSys;

impl IAMStoreSys {
    // fetches all policy docs from cache.
    // If bucketName is non-empty, returns policy docs matching the bucket.
    pub async fn list_cached_policy_docs(&self, _ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        let cache = self.rlock();
        Ok(policy_docs_matching_bucket(&cache.iam_policy_docs_map, bucket_name))
    }
}
