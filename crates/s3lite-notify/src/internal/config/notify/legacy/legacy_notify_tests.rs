use super::*;
use crate::internal::{config, event::target};
use crate::pkg::net::{parse_host, parse_httpurl, parse_url};
use std::collections::HashMap;
use std::time::Duration;

mod legacy_notify_migration;
mod legacy_notify_defaults;
use legacy_notify_migration::{NAME, config_for};
