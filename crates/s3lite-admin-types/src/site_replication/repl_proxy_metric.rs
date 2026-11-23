use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::proxy_metric::ProxyMetric;

/// ReplProxyMetric holds stats for replication proxying
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplProxyMetric {
    #[serde(rename = "putTaggingProxyTotal")]
    pub put_tag_total: u64,
    #[serde(rename = "getTaggingProxyTotal")]
    pub get_tag_total: u64,
    #[serde(rename = "removeTaggingProxyTotal")]
    pub rmv_tag_total: u64,
    #[serde(rename = "getProxyTotal")]
    pub get_total: u64,
    #[serde(rename = "headProxyTotal")]
    pub head_total: u64,
    #[serde(rename = "putTaggingProxyFailed")]
    pub put_tag_failed_total: u64,
    #[serde(rename = "getTaggingProxyFailed")]
    pub get_tag_failed_total: u64,
    #[serde(rename = "removeTaggingProxyFailed")]
    pub rmv_tag_failed_total: u64,
    #[serde(rename = "getProxyFailed")]
    pub get_failed_total: u64,
    #[serde(rename = "headProxyFailed")]
    pub head_failed_total: u64,
}

impl ReplProxyMetric {
// Add updates proxy metrics
    pub fn add_entry(&mut self, p2: ReplProxyMetric) {
        let summary = self;
        summary.get_total += p2.get_total;
        summary.head_total += p2.head_total;
        summary.get_tag_total += p2.get_tag_total;
        summary.put_tag_total += p2.put_tag_total;
        summary.rmv_tag_total += p2.rmv_tag_total;
        summary.get_failed_total += p2.get_failed_total;
        summary.head_failed_total += p2.head_failed_total;
        summary.get_tag_failed_total += p2.get_tag_failed_total;
        summary.put_tag_failed_total += p2.put_tag_failed_total;
        summary.rmv_tag_failed_total += p2.rmv_tag_failed_total;
    }
}

// Go: `admin_types.ReplProxyMetric(peer.Proxied)` - conversion from the replication package's ProxyMetric.
impl From<ProxyMetric> for ReplProxyMetric {
    fn from(metric: ProxyMetric) -> Self {
        ReplProxyMetric {
            put_tag_total: metric.put_tag_total,
            get_tag_total: metric.get_tag_total,
            rmv_tag_total: metric.rmv_tag_total,
            get_total: metric.get_total,
            head_total: metric.head_total,
            put_tag_failed_total: metric.put_tag_failed_total,
            get_tag_failed_total: metric.get_tag_failed_total,
            rmv_tag_failed_total: metric.rmv_tag_failed_total,
            get_failed_total: metric.get_failed_total,
            head_failed_total: metric.head_failed_total,
        }
    }
}
