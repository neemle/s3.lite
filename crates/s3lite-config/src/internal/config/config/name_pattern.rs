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

/// The shape of a site or region name: a first character and at least one more, each of its own class.
pub(super) struct NamePattern {
    pub(super) first: fn(char) -> bool,
    pub(super) rest: fn(char) -> bool,
}

impl NamePattern {
pub(super) fn matches(&self, name: &str) -> bool {
        let mut characters = name.chars();
        characters.next().is_some_and(self.first) && !characters.as_str().is_empty() && characters.all(self.rest)
    }
}
