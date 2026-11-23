use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::q_stat::QStat;

/// InQueueMetric holds stats for objects in replication queue
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InQueueMetric {
    #[serde(rename = "curr")]
    pub curr: QStat,
    #[serde(rename = "avg")]
    pub avg: QStat,
    #[serde(rename = "max")]
    pub max: QStat,
}
