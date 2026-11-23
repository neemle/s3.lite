use crate::ser_go_float;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// XferStats holds transfer rate info for uploads/sec
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XferStats {
    #[serde(rename = "avgRate", serialize_with = "ser_go_float")]
    pub avg_rate: f64,
    #[serde(rename = "peakRate", serialize_with = "ser_go_float")]
    pub peak_rate: f64,
    #[serde(rename = "currRate", serialize_with = "ser_go_float")]
    pub curr_rate: f64,
}
