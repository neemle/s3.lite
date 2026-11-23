use crate::ser_go_float;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// QStat holds count and size for objects in the replication queue
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QStat {
    #[serde(rename = "count", serialize_with = "ser_go_float")]
    pub count: f64,
    #[serde(rename = "bytes", serialize_with = "ser_go_float")]
    pub bytes: f64,
}
