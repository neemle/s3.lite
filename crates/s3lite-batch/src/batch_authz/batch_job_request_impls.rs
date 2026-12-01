use crate::{BatchJobRequest, batch_canonical_prefixes};
use std::collections::HashMap;
use crate::pkg::policy;
use crate::pkg::policy::condition;
use crate::batch_authz::batch_authz_request::BatchAuthzRequest;

impl BatchJobRequest {
// startAuthzRequests are the bucket actions a job needs before it acts on any
    // object: the listings it walks. Object actions are authorized per object.
    pub fn start_authz_requests(&self) -> Vec<BatchAuthzRequest> {
        let list = |bucket: &str, prefixes: Vec<String>| -> Vec<BatchAuthzRequest> {
            let mut prefixes = prefixes;
            if prefixes.is_empty() {
                prefixes = vec![String::new()];
            }
            let mut reqs: Vec<BatchAuthzRequest> = Vec::new();
            for prefix in prefixes.iter() {
                let mut values: HashMap<String, Vec<String>> = HashMap::new();
                values.insert(condition::S3_PREFIX.name(), vec![prefix.clone()]);
                reqs.push(BatchAuthzRequest { action: policy::LIST_BUCKET_ACTION, bucket: bucket.to_string(), values: values.clone(), ..Default::default() });
                reqs.push(BatchAuthzRequest { action: policy::LIST_BUCKET_VERSIONS_ACTION, bucket: bucket.to_string(), values: values.clone(), ..Default::default() });
            }
            reqs
        };
        // The same order as Type() and the job pool.
        if let Some(replicate) = self.replicate.as_ref() {
            if !replicate.remote_to_local() {
                return list(&replicate.source.bucket, replicate.source.prefix.prefixes());
            }
        } else if let Some(key_rotate) = self.key_rotate.as_ref() {
            return list(&key_rotate.bucket, vec![key_rotate.prefix.clone()]);
        } else if let Some(expire) = self.expire.as_ref() {
            return list(&expire.bucket, batch_canonical_prefixes(&expire.prefix.prefixes()));
        }
        Vec::new()
    }

// jobSections counts the job types a definition holds. A job is one of them.
    pub fn job_sections(&self) -> i64 {
        [self.replicate.is_some(), self.key_rotate.is_some(), self.expire.is_some()].into_iter().filter(|defined| *defined).count() as i64
    }
}

#[cfg(test)]
#[path = "batch_job_request_impls_tests.rs"]
mod batch_job_request_impls_tests;
