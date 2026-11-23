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

// MappedPolicy represents a policy name mapped to a user or group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct MappedPolicy {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "policy", default)]
    pub policies: String,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub updated_at: Timestamp,
}

impl MappedPolicy {
// converts a mapped policy into a slice of distinct policies
    pub fn to_slice(&self) -> Vec<String> {
        let mut policies: Vec<String> = Vec::new();
        for policy in self.policies.split(',') {
            if policy.trim() == "" {
                continue;
            }
            policies.push(policy.to_string());
        }
        policies
    }

pub fn policy_set(&self) -> set::StringSet {
        set::create_string_set(self.to_slice())
    }
}
