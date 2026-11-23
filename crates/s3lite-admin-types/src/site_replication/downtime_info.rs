use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::downtime_stat::DowntimeStat;

/// DowntimeInfo - replication.DowntimeInfo: the link information of a peer
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DowntimeInfo {
    #[serde(rename = "duration")]
    pub duration: DowntimeStat,
    #[serde(rename = "count")]
    pub count: DowntimeStat,
}
