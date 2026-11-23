use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::ser_nil::iam_err_str;
use crate::users::iam_err_policy_entity_json::IAMErrPolicyEntityJson;

/// IAMErrPolicyEntity - represents errored out IAM policies for an entity
#[derive(Debug, Clone)]
pub struct IAMErrPolicyEntity {
    pub name: String,
    pub policies: Vec<String>,
    pub error: s3lite_errkit::Shared,
}

impl Default for IAMErrPolicyEntity {
    fn default() -> Self {
        IAMErrPolicyEntity { name: String::new(), policies: Vec::new(), error: anyhow!("").into() }
    }
}

impl PartialEq for IAMErrPolicyEntity {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.policies == other.policies && iam_err_str(&self.error) == iam_err_str(&other.error)
    }
}

impl Serialize for IAMErrPolicyEntity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        IAMErrPolicyEntityJson { name: self.name.clone(), policies: self.policies.clone(), error: iam_err_str(&self.error) }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for IAMErrPolicyEntity {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let j = IAMErrPolicyEntityJson::deserialize(deserializer)?;
        Ok(IAMErrPolicyEntity { name: j.name, policies: j.policies, error: anyhow!("{}", j.error).into() })
    }
}
