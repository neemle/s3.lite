use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

// ---------------------------------------------------------------------------------------------
// Add / Remove / Edit results
// ---------------------------------------------------------------------------------------------

/// ReplicateAddStatus - returns status of add replication request
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplicateAddStatus {
    #[serde(rename = "success")]
    pub success: bool,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "errorDetail", skip_serializing_if = "String::is_empty")]
    pub err_detail: String,
    #[serde(rename = "initialSyncErrorMessage", skip_serializing_if = "String::is_empty")]
    pub initial_sync_error_message: String,
}
