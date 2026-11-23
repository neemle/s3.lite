use s3lite_msgp as msgp;
use s3lite_s2 as s2;
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_types::cmd::{meta_data_pool_get, meta_data_pool_put};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{Receiver, Sender};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use futures::future::BoxFuture;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "metacacheBlock")]
pub struct MetacacheBlock {
    #[serde(skip)]
    pub data: Vec<u8>,
    #[serde(skip)]
    pub n: i32,
    #[serde(rename = "f")]
    pub first: String,
    #[serde(rename = "l")]
    pub last: String,
    #[serde(rename = "eos", default, skip_serializing_if = "std::ops::Not::not")]
    pub eos: bool,
}

impl MetacacheBlock {
// headerKV is the entry of the block index that goes into the metadata of the cache object: the JSON
    // `{"f": first, "l": last, "eos": true}` under the key of the block number (eos only on the last block).
    pub fn header_kv(&self) -> HashMap<String, String> {
        let end_of_stream = if self.eos { r#","eos":true"# } else { "" };
        let json = format!(r#"{{"f":{},"l":{}{end_of_stream}}}"#, serde_json::Value::from(self.first.as_str()), serde_json::Value::from(self.last.as_str()));
        HashMap::from([(format!("{}-metacache-part-{}", RESERVED_METADATA_PREFIX_LOWER, self.n), json)])
    }

// pastPrefix returns true if the given prefix is before start of the block.
    pub fn past_prefix(&self, prefix: &str) -> bool {
        if prefix == "" || self.first.starts_with(prefix) {
            return false;
        }
        // We have checked if prefix matches, so we can do direct compare.
        self.first.as_str() > prefix
    }

// endedPrefix returns true if the given prefix ends within the block.
    pub fn ended_prefix(&self, prefix: &str) -> bool {
        if prefix == "" || self.last.starts_with(prefix) {
            return false;
        }

        // We have checked if prefix matches, so we can do direct compare.
        self.last.as_str() > prefix
    }
}
