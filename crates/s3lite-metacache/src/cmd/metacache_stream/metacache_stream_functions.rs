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
use crate::cmd::metacache_stream::s2_stream_writer::S2StreamWriter;
use crate::cmd::metacache_stream::s2_stream_reader::S2StreamReader;
use crate::cmd::metacache_stream::walk_dir_writer::WalkDirWriter;
use crate::cmd::metacache_stream::bytes_buffer_writer::BytesBufferWriter;
use crate::cmd::metacache_stream::shared_writer_inner::SharedWriterInner;
use crate::cmd::metacache_stream::writer_state::WriterState;
use crate::cmd::metacache_stream::metacache_writer::MetacacheWriter;
use crate::cmd::metacache_stream::metacache_msgp_reader::MetacacheMsgpReader;
use crate::cmd::metacache_stream::metacache_reader::MetacacheReader;
use crate::cmd::metacache_stream::metacache_block_writer::MetacacheBlockWriter;
use crate::cmd::metacache_stream::metacache_next_block_fn::MetacacheNextBlockFn;
use crate::cmd::metacache_stream::block_pipeline::BlockPipeline;
use crate::cmd::metacache_stream::metacache_block::MetacacheBlock;

// The stream is an S2 stream (vendor::s2, byte-compatible with klauspost/compress/s2: Go readers accept it
// and this reader accepts Go output incl. S2-only blocks). msgp is replaced by rmp (a stand-in).

pub(super) fn mcs_eof() -> Error {
    anyhow::Error::new(s3lite_errkit::StreamEnd)
}

pub(super) fn mcs_unexpected_eof() -> Error {
    anyhow::Error::new(s3lite_errkit::unexpected_eof())
}

pub(super) fn mcs_is_eof(error: &Error) -> bool {
    s3lite_errkit::is_stream_end(error)
}

// mcs_eofToUnexpected turns io.EOF in the middle of an entry into io.ErrUnexpectedEOF.
pub(super) fn mcs_eof_to_unexpected(error: Error) -> Error {
    if mcs_is_eof(&error) { mcs_unexpected_eof() } else { error }
}

pub(super) fn mcs_io_err(error: &std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        mcs_eof()
    } else {
        s3lite_errkit::dup_io(error).into()
    }
}

pub(super) fn mcs_vre(error: rmp::decode::ValueReadError) -> Error {
    match error {
        rmp::decode::ValueReadError::InvalidMarkerRead(ioe) | rmp::decode::ValueReadError::InvalidDataRead(ioe) => mcs_io_err(&ioe),
        rmp::decode::ValueReadError::TypeMismatch(marker) => anyhow!("msgp: type mismatch: {marker:?}"),
    }
}

// newS2StreamWriter is s2.NewWriter(w, s2.WriterBlockSize(blockSize), s2.WriterConcurrency(2)).
pub(crate) fn new_s2_stream_writer<W: tokio::io::AsyncWrite + Send + Unpin + 'static>(writer: W, block_size: usize) -> S2StreamWriter {
    s2::new_writer(writer, vec![s2::writer_block_size(block_size), s2::writer_concurrency(2)])
}

// newS2StreamReader is s2.NewReader(r) over a blocking reader.
pub(crate) fn new_s2_stream_reader<R: std::io::Read>(reader: R) -> S2StreamReader<R> {
    s2::new_reader_sync(reader)
}

// newMetacacheWriter will create a serializer that will write objects in given order to the output.
// Provide a block size that affects latency. If 0 a default of 128KiB will be used.
// Block size can be up to 4MiB.
pub fn new_metacache_writer(out: WalkDirWriter, block_size: usize) -> MetacacheWriter {
    let block_size = if block_size < 8 << 10 { 128 << 10 } else { block_size };
    MetacacheWriter {
        stream_err: Arc::new(std::sync::Mutex::new(None)),
        state: WriterState::Idle(out),
        block_size,
        stream_wg: None,
        reuse_blocks: false,
    }
}

// streamEntries writes the entries received on rx; the first error is kept in streamErr and the rest is discarded.
pub(super) async fn stream_entries(
    mut receiver: Receiver<MetaCacheEntry>,
    mw: SharedWriterInner,
    stream_err: Arc<std::sync::Mutex<Option<Error>>>,
    reuse_blocks: bool,
) {
    while let Some(entry) = receiver.recv().await {
        if entry.listing_set.is_some() && stream_err.lock().unwrap().is_none() {
            *stream_err.lock().unwrap() = Some(anyhow!("metacacheWriter: unresolved listing entry"));
        }
        if entry.name.is_empty() || stream_err.lock().unwrap().is_some() {
            continue;
        }
        let mut guard = mw.lock().await;
        if let Err(err) = guard.write_entry(entry, reuse_blocks).await {
            *stream_err.lock().unwrap() = Some(err);
        }
    }
}

// newMetacacheReader creates a new cache reader.
// Nothing will be read from the stream yet.
// TODO(port): Go takes io.Reader; a blocking std::io::Read is used here (wrap async readers in SyncIoBridge).
pub fn new_metacache_reader(reader: Box<dyn Read + Send>) -> MetacacheReader {
    let dec = new_s2_stream_reader(reader);
    let mr = MetacacheMsgpReader { reader: dec };
    MetacacheReader {
        mr: mr,
        closer: Some(Box::new(move || {
            // dec.Reset(nil); s2DecPool.Put(dec); readMsgpReaderPoolPut(mr)
        })),
        creator: true,
        current: MetaCacheEntry::default(),
        err: None,
    }
}

// newMetacacheBlockWriter provides a streaming block writer.
// Each block is the size of the capacity of the input channel.
// The caller should close to indicate the stream has ended.
pub fn new_metacache_block_writer(r#in: Receiver<MetaCacheEntry>, next_block: MetacacheNextBlockFn) -> MetacacheBlockWriter {
    let stream_err: Arc<std::sync::Mutex<Option<Error>>> = Arc::new(std::sync::Mutex::new(None));
    let block_entries = r#in.max_capacity();
    let buffer = BytesBufferWriter::default();
    let pipeline = BlockPipeline {
        current: MetacacheBlock::default(),
        block: new_metacache_writer(Box::new(buffer.clone()), 1 << 20),
        buf: buffer,
        stream_err: stream_err.clone(),
        next_block,
    };
    let wg = tokio::spawn(pipeline.run(r#in, block_entries));
    MetacacheBlockWriter { wg: Some(wg), stream_err, block_entries }
}
