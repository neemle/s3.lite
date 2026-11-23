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

// metadata stream format:
//
// The stream is s2 compressed.
// https://github.com/klauspost/compress/tree/master/s2#s2-compression
// This ensures integrity and reduces the size typically by at least 50%.
//
// All stream elements are msgpack encoded.
//
// 1 Integer, metacacheStreamVersion of the writer.
// This can be used for managing breaking changes.
//
// For each element:
// 1. Bool. If false at end of stream.
// 2. String. Name of object. Directories contains a trailing slash.
// 3. Binary. Blob of metadata. Length 0 on directories.
// ... Next element.
//
// Streams can be assumed to be sorted in ascending order.
// If the stream ends before a false boolean it can be assumed it was truncated.

pub const METACACHE_STREAM_VERSION: u8 = 2;

// SKIP_DEPTH is what the decoder needs for a scalar, a string or a blob (it counts the element, its text and its bytes).
pub(super) const SKIP_DEPTH: usize = 3;
