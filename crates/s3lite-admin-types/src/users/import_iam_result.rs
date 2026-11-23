use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::iam_entities::IAMEntities;
use crate::users::iam_err_entities::IAMErrEntities;

/// ImportIAMResult - represents the structure iam import response
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportIAMResult {
    // Skipped entries while import
    // This could be due to groups, policies etc missing for the user
    #[serde(rename = "skipped")]
    pub skipped: IAMEntities,
    // Removed entries - this could be due to groups, policies etc missing for the user
    #[serde(rename = "removed")]
    pub removed: IAMEntities,
    // Newly added entries
    #[serde(rename = "added")]
    pub added: IAMEntities,
    // Failed entries while import. This would have details of the failed entities with respective errors
    #[serde(rename = "failed")]
    pub failed: IAMErrEntities,
}
