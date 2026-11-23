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

/// Site - holds site info - name and region.
#[derive(Debug, Clone, Default)]
pub struct Site {
    pub name: String,
    pub region: String,
}

impl Site {
/// Update safe update the new site name and region
    pub fn update(&mut self, n: Site) {
        self.name = n.name;
        self.region = n.region;
    }

/// Name returns currently configured site name
    pub fn name(&self) -> String {
        self.name.clone()
    }

/// Region returns currently configured site region
    pub fn region(&self) -> String {
        self.region.clone()
    }
}
