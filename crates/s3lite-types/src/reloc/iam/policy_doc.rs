use crate::reloc::iam::iam_store_is_zero;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_policy::domain::policy;
use serde::{Deserialize, Serialize};
use std::any::Any;
use crate::reloc::iam::path_policy::{get_policy_doc_path, utc_now};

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

/// The built-in definition `whole` as the original server can read it: without the statements on S3 Tables, whose
/// resources it rejects.
fn readable_form(whole: &policy::Policy) -> policy::Policy {
    let mut readable = whole.clone();
    readable.statements.retain(|statement| !statement.is_table());
    readable
}

/// What `received`, sent or loaded as the policy `name`, stands for: the form of the built-in of that name that the
/// original server can read is that built-in.
pub fn whole_built_in(name: &str, received: policy::Policy) -> policy::Policy {
    match policy::DEFAULT_POLICIES.iter().find(|canned| canned.name == name) {
        Some(canned) if readable_form(&canned.definition) == received => canned.definition.clone(),
        _ => received,
    }
}

/// The bytes to store at `path` for the record `item`, serialised as `data`, on a volume the original server reads
/// too. The original loads no identity at all beside a policy it cannot read. The built-in definition of the policy
/// stored there is written with `Policy` in the form it can read, and whole as `FullPolicy`, a member it ignores.
pub fn shared_policy_form(path: &str, item: &(dyn Any + Send + Sync), data: Vec<u8>) -> Vec<u8> {
    #[derive(Serialize)]
    struct Shared<'a> {
        #[serde(flatten)]
        readable: PolicyDoc,
        #[serde(rename = "FullPolicy")]
        full_policy: &'a policy::Policy,
    }
    let Some(doc) = item.downcast_ref::<PolicyDoc>() else { return data };
    let built_in = policy::DEFAULT_POLICIES
        .iter()
        .any(|canned| get_policy_doc_path(&canned.name) == path && canned.definition == doc.policy);
    let mut readable = doc.clone();
    readable.policy = readable_form(&doc.policy);
    if !built_in || readable.policy == doc.policy {
        return data;
    }
    // only a built-in definition gets this far, and it serialises like the record `data` was made of
    wire_json::to_vec(&Shared { readable, full_policy: &doc.policy }).unwrap_or(data)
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
