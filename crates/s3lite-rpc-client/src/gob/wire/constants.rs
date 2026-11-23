use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;

pub(super) const FIRST_USER_ID: i64 = 65;

pub(super) const MAX_MESSAGE: u64 = 1 << 30;
