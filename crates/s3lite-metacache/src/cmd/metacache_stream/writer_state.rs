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
use crate::cmd::metacache_stream::walk_dir_writer::WalkDirWriter;
use crate::cmd::metacache_stream::shared_writer_inner::SharedWriterInner;

// WriterState is where a metacache writer is in its life: its output is only turned into a stream by the first write.
pub(super) enum WriterState {
    // Nothing was written yet (also after a reset): the output the stream goes to.
    Idle(WalkDirWriter),
    Open(SharedWriterInner),
    // Closed (or failed to start); a reset starts a new stream.
    Closed,
}
