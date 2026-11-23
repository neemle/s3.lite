use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;

// ---- decoder ----

#[derive(Clone, Debug)]
pub(super) enum Def {
    Struct(Vec<(String, i64)>),
    Slice(i64),
    Map(i64, i64),
}
