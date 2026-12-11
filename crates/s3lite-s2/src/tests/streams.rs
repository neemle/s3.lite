//! The stream side: the writer and its options and failures, the framing decoder on hand-built streams, and the async
//! and sync readers over sources that are slow, interrupted or broken.
use super::encoder::random_bytes;
use super::{Sink, Source};
use crate as s2;
use crate::format::{crc, set_chunk_length, MAGIC_CHUNK};
use s3lite_rt::block_on;
use std::io::Read;
use tokio::io::AsyncReadExt;

mod stream_decoding;
mod stream_writing;
use stream_decoding::{decode_sync};
