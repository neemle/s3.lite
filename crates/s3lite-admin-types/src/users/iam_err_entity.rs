use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::ser_nil::iam_err_str;
use crate::users::iam_err_entity_json::IAMErrEntityJson;

/// IAMErrEntity - represents errored out IAM entity
#[derive(Debug, Clone)]
pub struct IAMErrEntity {
    pub name: String,
    pub error: s3lite_errkit::Shared,
}

impl Default for IAMErrEntity {
    fn default() -> Self {
        IAMErrEntity { name: String::new(), error: anyhow!("").into() }
    }
}

impl PartialEq for IAMErrEntity {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && iam_err_str(&self.error) == iam_err_str(&other.error)
    }
}

impl Serialize for IAMErrEntity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        IAMErrEntityJson { name: self.name.clone(), error: iam_err_str(&self.error) }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for IAMErrEntity {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let j = IAMErrEntityJson::deserialize(deserializer)?;
        Ok(IAMErrEntity { name: j.name, error: anyhow!("{}", j.error).into() })
    }
}
