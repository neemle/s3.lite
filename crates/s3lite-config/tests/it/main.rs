//! Integration tests of s3lite-config: public contract only (`s3lite_config::{internal::config, pkg}`).
//!
//! The test types of the reference-diff test live here, at the root of the test crate, because `pkg::quick` names
//! the package of a type from its Rust path (`it::Cfg` is `main.Cfg`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod tmp_repro;
mod api_batch;
mod certs;
mod common;
mod reflect_decode;
mod console;
mod edges;
/// A type below `internal`: messages name it by the module under it, as the original names its packages.
mod internal {
    pub mod widget {
        #[derive(Default, serde::Serialize, serde::Deserialize)]
        pub struct Settings {
            pub version: String,
        }
    }
}
mod kvs;
mod limits;
mod misc;
mod more;
mod panics;
mod quick_diff;
mod quick_ext;
mod setkvs;
mod storageclass;
mod subsystems;
mod terminal;
mod ui_errors;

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
