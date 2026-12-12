use crate::reloc::iam::iam_store_is_zero;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_policy::domain::policy;
use serde::{Deserialize, Serialize};
use std::any::Any;
use crate::reloc::iam::path_policy::utc_now;

// PolicyDoc represents an IAM policy with some metadata.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(from = "StoredPolicyDoc")]
pub struct PolicyDoc {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "Version", default, skip_serializing_if = "iam_store_is_zero")] // json:",omitempty"
    pub version: i64,
    #[serde(rename = "Policy", default)]
    pub policy: policy::Policy,
    #[serde(rename = "CreateDate", default, with = "s3lite_time::rfc3339_field")]
    pub create_date: Timestamp,
    #[serde(rename = "UpdateDate", default, with = "s3lite_time::rfc3339_field")]
    pub update_date: Timestamp,
}

/// The members of a stored document. `FullPolicy` is there when [`shared_policy_form`] left statements out of `Policy`.
#[derive(Deserialize)]
struct StoredPolicyDoc {
    #[serde(rename = "deleted", default)]
    deleted: bool,
    #[serde(rename = "Version", default)]
    version: i64,
    #[serde(rename = "Policy", default)]
    policy: policy::Policy,
    #[serde(rename = "CreateDate", default, with = "s3lite_time::rfc3339_field")]
    create_date: Timestamp,
    #[serde(rename = "UpdateDate", default, with = "s3lite_time::rfc3339_field")]
    update_date: Timestamp,
    #[serde(rename = "FullPolicy", default)]
    full_policy: Option<policy::Policy>,
}

impl From<StoredPolicyDoc> for PolicyDoc {
    fn from(stored: StoredPolicyDoc) -> PolicyDoc {
        let StoredPolicyDoc { deleted, version, policy, create_date, update_date, full_policy } = stored;
        PolicyDoc { deleted, version, policy: full_policy.unwrap_or(policy), create_date, update_date }
    }
}

/// The bytes to store for the record `item`, serialised as `data`, on a volume the original server reads too. The original
/// rejects S3 Tables resources, and loads no identity at all beside a policy it cannot read. A built-in definition that has
/// such statements is written with `Policy` without them, and whole as `FullPolicy`, a member the original ignores.
pub fn shared_policy_form(item: &(dyn Any + Send + Sync), data: Vec<u8>) -> serde_json::Result<Vec<u8>> {
    #[derive(Serialize)]
    struct Shared<'a> {
        #[serde(flatten)]
        readable: PolicyDoc,
        #[serde(rename = "FullPolicy")]
        full_policy: &'a policy::Policy,
    }
    let Some(doc) = item.downcast_ref::<PolicyDoc>() else { return Ok(data) };
    let built_in = policy::DEFAULT_POLICIES.iter().any(|canned| canned.definition == doc.policy);
    if !built_in || !doc.policy.statements.iter().any(policy::Statement::is_table) {
        return Ok(data);
    }
    let mut readable = doc.clone();
    readable.policy.statements.retain(|statement| !statement.is_table());
    wire_json::to_vec(&Shared { readable, full_policy: &doc.policy })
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
