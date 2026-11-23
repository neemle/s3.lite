use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    DecodeRange, DecodeRequest, EncodeSink, Erasure, ReadAt, ReadPlan, ReaderAtShared,
    ShardFileSpec, ShardIo, ShardWriter, close_bitrot_writers, new_bitrot_writer, new_erasure,
    new_streaming_bitrot_writer_buffer,
};
use s3lite_types::domain::types::{ErasureError, RequestError};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

/// What a scripted shard reader does when it is asked.
#[derive(Clone, Copy)]
pub(super) enum Behaviour {
    Serve,
    ServeAtMost(usize),
    Fail(SE),
}
