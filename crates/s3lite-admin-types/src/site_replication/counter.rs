use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// Counter denotes the counts
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counter {
    // Counted last 1hr
    #[serde(rename = "last1hr")]
    pub last1hr: u64,
    // Counted last 1m
    #[serde(rename = "last1m")]
    pub last1m: u64,
    // Total count
    #[serde(rename = "total")]
    pub total: u64,
}
