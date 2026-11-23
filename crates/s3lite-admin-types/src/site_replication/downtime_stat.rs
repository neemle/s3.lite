use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// DowntimeStat - replication.Stat: the aggregates of a downtime series
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DowntimeStat {
    #[serde(rename = "total")]
    pub total: i64,
    #[serde(rename = "avg")]
    pub avg: i64,
    #[serde(rename = "max")]
    pub max: i64,
}
