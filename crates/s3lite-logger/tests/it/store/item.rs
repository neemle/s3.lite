use s3lite_logger::internal::store as store;
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{BatchConfig, Key, Store, StoreTarget, new_batch, new_queue_store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::store::constants::POISON;

/// The one item type of every test: a generic store is measured per type, so a second type would be a second copy of
/// the code to cover. The value `POISON` cannot be serialized.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub(super) struct Item(pub(super) String);

impl From<&str> for Item {
    fn from(text: &str) -> Item {
        Item(text.to_string())
    }
}

impl PartialEq<&str> for Item {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl serde::Serialize for Item {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        if self.0 == POISON {
            return Err(serde::ser::Error::custom("cannot be written"));
        }
        serializer.serialize_str(&self.0)
    }
}
