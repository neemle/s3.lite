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

/// ErrorConfig holds the config error types
/// (Go type-set constraint `ErrConfigGeneric | ErrConfigNotFound`)
pub trait ErrorConfig: Default {
    fn set_msg(&mut self, message: String);
}
