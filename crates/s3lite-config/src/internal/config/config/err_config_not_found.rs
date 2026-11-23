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
use crate::internal::config::config::err_config_generic::ErrConfigGeneric;
use crate::internal::config::config::register_kvs::error;

/// ErrConfigNotFound is an error to indicate
/// that a config parameter is not found
#[derive(Debug, Clone, Default)]
pub struct ErrConfigNotFound {
    pub err_config_generic: ErrConfigGeneric,
}

impl ErrorConfig for ErrConfigNotFound {
    fn set_msg(&mut self, message: String) {
        self.err_config_generic.set_msg(message);
    }
}

impl ErrConfigNotFound {
pub fn error(&self) -> String {
        self.err_config_generic.error()
    }
}

impl std::fmt::Display for ErrConfigNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.err_config_generic.msg)
    }
}

impl std::error::Error for ErrConfigNotFound {}
