use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::info_service_account_resp::InfoServiceAccountResp;

/// TemporaryAccountInfoResp is the response body of the info temporary call
/// (Go: `type TemporaryAccountInfoResp InfoServiceAccountResp`).
pub type TemporaryAccountInfoResp = InfoServiceAccountResp;
