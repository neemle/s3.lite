use std::collections::HashMap;
use crate::pkg::policy;
use crate::pkg::policy::condition;
use crate::batch_authz::constants::{BATCH_REQUEST_CONDITION_KEYS, BATCH_SERVER_CONDITION_KEYS};

// batchAuthzRequest is one action a batch job is about to take.
#[derive(Clone, Default)]
pub struct BatchAuthzRequest {
    pub action: policy::Action,
    pub bucket: String,
    pub object: String, // empty for a bucket action
    // versionID is the version an object version action addresses.
    pub version_id: String,
    // tags are the current tags of the object version acted on.
    pub tags: String,
    // tagsUnknown is set when the job does not read the version it acts
    // on, so s3:ExistingObjectTag is context it does not have.
    pub tags_unknown: bool,
    // values are request values the job supplies itself, such as the
    // listing prefix or the encryption and retention it writes, keyed by
    // condition key name.
    pub values: HashMap<String, Vec<String>>,
}

impl BatchAuthzRequest {
// suppliedConditionKeys returns the condition keys whose values req provides.
    pub fn supplied_condition_keys(&self) -> HashMap<String, bool> {
        let mut supplied: HashMap<String, bool> = HashMap::with_capacity(BATCH_SERVER_CONDITION_KEYS.len() + self.values.len());
        for (k, _) in BATCH_SERVER_CONDITION_KEYS.iter() {
            supplied.insert(k.clone(), true);
        }
        if self.tags_unknown {
            supplied.remove(&condition::EXISTING_OBJECT_TAG.to_key().string());
        }
        for (name, _) in self.values.iter() {
            if let Some(key) = BATCH_REQUEST_CONDITION_KEYS.get(name) {
                supplied.insert(key.to_key().string(), true);
            }
            if name.starts_with(&(condition::REQUEST_OBJECT_TAG.name() + "/")) {
                supplied.insert(condition::REQUEST_OBJECT_TAG.to_key().string(), true);
            }
        }
        supplied
    }
}

#[cfg(test)]
#[path = "batch_authz_request_tests.rs"]
mod batch_authz_request_tests;
