//! Integration tests of s3lite-config: public contract only (`crate::{internal::config, pkg}`).
//!
//! The test types of the Go-diff test live here, at the root of the test crate, because `pkg::quick` names the Go
//! package of a type from its Rust path (`it::Cfg` is `main.Cfg`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) mod api_batch;
pub(crate) mod certs;
pub(crate) mod common;
pub(crate) mod godecode;
pub(crate) mod console;
pub(crate) mod edges;
pub(crate) mod kvs;
pub(crate) mod misc;
pub(crate) mod more;
pub(crate) mod panics;
pub(crate) mod quick_diff;
pub(crate) mod quick_ext;
pub(crate) mod setkvs;
pub(crate) mod storageclass;
pub(crate) mod subsystems;
pub(crate) mod ui_errors;

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Inner {
    #[serde(rename = "a")]
    pub count: i64,
    #[serde(rename = "b")]
    pub tags: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Cfg {
    pub version: String,
    pub name: String,
    pub count: i64,
    pub ratio: f64,
    pub on: bool,
    pub tags: Option<Vec<String>>,
    #[serde(rename = "in")]
    pub inner: Inner,
    #[serde(rename = "m")]
    pub entries: Option<BTreeMap<String, String>>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct NoVer {
    pub name: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct BadVer {
    pub version: i64,
}
