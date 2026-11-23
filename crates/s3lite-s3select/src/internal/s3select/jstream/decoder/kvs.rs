use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;
use crate::internal::s3select::jstream::decoder::kv::KV;
use crate::internal::s3select::jstream::decoder::go_marshal::{go_marshal_key, go_marshal_value};

/// KVS - represents key values in an JSON object
#[derive(Debug, Clone, Default)]
pub struct KVS(pub Vec<KV>);

impl KVS {
/// MarshalJSON - implements converting a KVS datastructure into a JSON
    /// object with multiple keys and values.
    pub fn marshal_json(&self) -> Vec<u8> {
        let kvs = &self.0;
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"{");
        for (i, kv) in kvs.iter().enumerate() {
            go_marshal_key(&kv.key, &mut bytes);
            bytes.push(b':');
            go_marshal_value(&kv.value, &mut bytes);
            if i < kvs.len() - 1 {
                bytes.extend_from_slice(b",");
            }
        }
        bytes.extend_from_slice(b"}");
        bytes
    }
}
