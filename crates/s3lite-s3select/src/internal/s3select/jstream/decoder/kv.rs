use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;

// NOTE(port): Go's `any` is serde_json::Value here. Objects (both map[string]any and KVS) become
// serde_json::Value::Object; this needs serde_json's `preserve_order` feature to keep the KVS key order.

/// KV contains a key and value pair parsed from a decoded object
#[derive(Debug, Clone)]
pub struct KV {
    pub key: std::string::String,
    pub value: serde_json::Value,
}
