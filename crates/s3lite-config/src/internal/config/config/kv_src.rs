use crate::internal::config::help::{HelpKV, HelpKVS};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;
use parking_lot::RwLock;
use crate::consts;
use s3lite_s3client::set;
use crate::internal::config::constants::{ENV_REGION, ENV_REGION_NAME, ENV_SITE_NAME, ENV_SITE_REGION};
use crate::prelude::Result;
use std::io::{BufRead, Read};
use crate::pkg::env;
use crate::internal::config::config::value_source::ValueSource;

/// KVSrc represents a configuration parameter key and value along with the
/// source of the value.
#[derive(Debug, Clone, Default)]
pub struct KVSrc {
    pub key: String,
    pub value: String,
    pub src: ValueSource,
}
