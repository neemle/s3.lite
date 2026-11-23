use crate::ser_go_float32;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// WorkerStat has stats on number of replication workers
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerStat {
    #[serde(rename = "curr")]
    pub curr: i32,
    #[serde(rename = "avg", serialize_with = "ser_go_float32")]
    pub avg: f32,
    #[serde(rename = "max")]
    pub max: i32,
}
