use crate::AccountStatus;
use crate::GroupStatus;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const ACCOUNT_ENABLED: AccountStatus = AccountStatus::from_static("enabled");

pub const ACCOUNT_DISABLED: AccountStatus = AccountStatus::from_static("disabled");

pub const GROUP_ENABLED: GroupStatus = GroupStatus::from_static("enabled");

pub const GROUP_DISABLED: GroupStatus = GroupStatus::from_static("disabled");

// Access key list types (value of the `listType` query parameter).
pub const ACCESS_KEY_LIST_USERS_ONLY: &str = "users-only";

pub const ACCESS_KEY_LIST_STS_ONLY: &str = "sts-only";

pub const ACCESS_KEY_LIST_SVCACC_ONLY: &str = "svcacc-only";

pub const ACCESS_KEY_LIST_ALL: &str = "all";
