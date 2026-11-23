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
use crate::internal::config::config::error_config::ErrorConfig;
use crate::internal::config::config::register_kvs::error;

/// ErrConfigGeneric is a generic config type
#[derive(Debug, Clone, Default)]
pub struct ErrConfigGeneric {
    pub msg: String,
}

impl ErrorConfig for ErrConfigGeneric {
    fn set_msg(&mut self, message: String) {
        self.msg = message;
    }
}

impl ErrConfigGeneric {
pub fn set_msg(&mut self, message: String) {
        self.msg = message;
    }

pub fn error(&self) -> String {
        self.msg.clone()
    }
}

impl std::fmt::Display for ErrConfigGeneric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.msg)
    }
}

impl std::error::Error for ErrConfigGeneric {}
