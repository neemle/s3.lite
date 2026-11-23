use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;

// HealItemType - specify the type of heal operation in a healing result
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HealItemType(pub std::borrow::Cow<'static, str>);

impl HealItemType {
pub fn string(&self) -> String {
        self.0.to_string()
    }
}

impl std::fmt::Display for HealItemType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for HealItemType {
    fn from(text: &str) -> Self {
        HealItemType(std::borrow::Cow::Owned(text.to_string()))
    }
}

impl From<String> for HealItemType {
    fn from(text: String) -> Self {
        HealItemType(std::borrow::Cow::Owned(text))
    }
}
