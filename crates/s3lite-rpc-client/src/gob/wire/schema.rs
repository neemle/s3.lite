use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;

/// Type description of a gob value (the Go type, by structure).
#[derive(Clone, Debug)]
pub(crate) enum Schema {
    Int,
    Uint,
    Bytes,
    Str,
    Slice(Box<Schema>),
    Map(Box<Schema>, Box<Schema>),
    Struct(&'static str, Vec<(&'static str, &'static str, Schema)>),
}
