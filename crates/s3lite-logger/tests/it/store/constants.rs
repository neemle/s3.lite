use s3lite_logger::internal::store as store;
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{BatchConfig, Key, Store, StoreTarget, new_batch, new_queue_store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub(super) static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The value text that cannot be written.
pub(super) const POISON: &str = "poison";
