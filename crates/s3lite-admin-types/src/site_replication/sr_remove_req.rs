use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRRemoveReq - arg body for SRRemoveReq
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRRemoveReq {
    #[serde(rename = "requestingDepID")]
    pub requesting_dep_id: String,
    // Go: a nil []string, which is what a remove-all request sends, encodes as `null`.
    #[serde(rename = "sites", deserialize_with = "crate::gomap::vec_null_ok")]
    pub site_names: Vec<String>,
    #[serde(rename = "all")]
    pub remove_all: bool, // true if all sites are to be removed.
}
