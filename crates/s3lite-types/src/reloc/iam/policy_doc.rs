use crate::reloc::iam::iam_store_is_zero;
use parking_lot::RwLock as PLRwLock;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use const_format::concatcp;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::reloc::iam::path_policy::utc_now;

// PolicyDoc represents an IAM policy with some metadata.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct PolicyDoc {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "Version", default, skip_serializing_if = "iam_store_is_zero")] // json:",omitempty"
    pub version: i64,
    #[serde(rename = "Policy", default)]
    pub policy: policy::Policy,
    #[serde(rename = "CreateDate", default, with = "s3lite_time::go_json")]
    pub create_date: Timestamp,
    #[serde(rename = "UpdateDate", default, with = "s3lite_time::go_json")]
    pub update_date: Timestamp,
}

impl PolicyDoc {
pub fn update(&mut self, policy: policy::Policy) {
        let now = utc_now().round(std::time::Duration::from_millis(1));
        self.update_date = now.clone();
        if self.create_date.is_zero() {
            self.create_date = now;
        }
        self.policy = policy;
    }

// parseJSON parses both the old and the new format for storing policy
    // definitions.
    //
    // The on-disk format of policy definitions has changed (around early 12/2021)
    // from policy.Policy to PolicyDoc. To avoid a migration, loading supports
    // both the old and the new formats.
    pub fn parse_json(&mut self, data: &[u8]) -> Result<()> {
        // json := jsoniter.ConfigCompatibleWithStandardLibrary
        let mut doc = PolicyDoc::default();
        match serde_json::from_slice::<PolicyDoc>(data) {
            Err(error) => {
                match serde_json::from_slice::<policy::Policy>(data) {
                    Err(_err2) => {
                        // Just return the first error.
                        return Err(error.into());
                    }
                    Ok(policy) => {
                        doc.policy = policy;
                    }
                }
                self.policy = doc.policy;
                Ok(())
            }
            Ok(document) => {
                *self = document;
                Ok(())
            }
        }
    }
}
