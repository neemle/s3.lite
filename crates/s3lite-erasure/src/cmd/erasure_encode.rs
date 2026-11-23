//! PORT OF go-src/cmd/erasure-encode.go (110 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::bitrot_streaming::ShardWriter;
use crate::cmd::erasure_coding::Erasure;
use crate::cmd::erasure_metadata_utils::{OBJECT_OP_IGNORED_ERRS, reduce_write_quorum_errs};
use crate::cmd::format_erasure::count_errs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::prelude::{Error, Result};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use tokio::io::AsyncRead;

// Writes to multiple writers
pub(crate) struct MultiWriter {
    pub writers: Vec<Option<ShardWriter>>,
    pub write_quorum: i64,
    pub errs: Vec<Option<Error>>,
}

impl MultiWriter {
    // The writers of one shard set; none has failed yet.
    pub(crate) fn new(writers: Vec<Option<ShardWriter>>, write_quorum: i64) -> Self {
        let errs = writers.iter().map(|_| None).collect();
        MultiWriter { writers, write_quorum, errs }
    }

    // Write writes data to writers.
    pub async fn write_from(&mut self, ctx: &Ctx, blocks: &[Vec<u8>]) -> Result<()> {
        for i in 0..self.writers.len() {
            if self.errs[i].is_some() {
                continue;
            }
            self.write_shard(i, &blocks[i]).await;
        }

        // If nilCount >= p.writeQuorum, we return nil. This is because HealFile() uses
        // CreateFile with p.writeQuorum=1 to accommodate healing of single disk.
        // i.e if we do no return here in such a case, reduceWriteQuorumErrs() would
        // return a quorum error to HealFile().
        let nil_count = count_errs(&self.errs, None) as i64;
        if nil_count >= self.write_quorum {
            return Ok(());
        }
        Err(self.quorum_error(ctx))
    }

    // Writes one block to the writer of shard `i`; a failed write drops that writer.
    async fn write_shard(&mut self, i: usize, block: &[u8]) {
        let Some(writer) = self.writers[i].as_mut() else {
            self.errs[i] = Some(StorageError::DiskNotFound.into());
            return;
        };
        self.errs[i] = writer.write(block).await.err();
        if self.errs[i].is_some() {
            self.writers[i] = None;
        }
    }

    // The write quorum was not reached: the reduced error with the offline-disk count appended.
    fn quorum_error(&mut self, ctx: &Ctx) -> Error {
        let write_err = reduce_write_quorum_errs(ctx, &mut self.errs, &OBJECT_OP_IGNORED_ERRS, self.write_quorum);
        // fmt.Errorf("%w (offline-disks=%d/%d)", writeErr, ...): the quorum error stays reachable (errors.Is), which is
        // what makes the start-up retry loop (configRetriableErrors) treat it as retriable.
        let message = format!("{} (offline-disks={}/{})", write_err.as_ref().map(std::string::ToString::to_string).unwrap_or_default(), count_errs(&self.errs, Some(&StorageError::DiskNotFound)), self.writers.len());
        anyhow::Error::new(WrappedErr { msg: message, err: write_err })
    }
}

// wrappedErr is an error created with fmt.Errorf("...%w...", err): its message is `msg`, `err` is the wrapped error
// that errors.Is / chain() find.
#[derive(Debug)]
pub(crate) struct WrappedErr {
    pub msg: String,
    pub err: Option<anyhow::Error>,
}

impl std::fmt::Display for WrappedErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for WrappedErr {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.err.as_ref().map(|wrapped| {
            let inner: &(dyn std::error::Error + Send + Sync + 'static) = wrapped.as_ref();
            inner as &(dyn std::error::Error + 'static)
        })
    }
}

// The shard writers an Encode writes to and how many of them must succeed.
pub struct EncodeSink<'a> {
    pub writers: &'a mut Vec<Option<ShardWriter>>,
    pub quorum: i64,
}

impl Erasure {
    // Encode reads from the reader, erasure-encodes the data and writes to the writers.
    pub async fn encode_value(&self, ctx: &Ctx, source: &mut (dyn AsyncRead + Send + Unpin), sink: EncodeSink<'_>, buffer: &mut [u8]) -> Result<i64> {
        let EncodeSink { writers, quorum } = sink;
        let mut writer = self.multi_writer(writers, quorum)?;
        let res = self.encode_blocks(ctx, source, &mut writer, buffer).await;
        *writers = std::mem::take(&mut writer.writers); // writers slice is shared with the caller in Go
        res
    }

    // The writers of a shard set for a write quorum: the shared slice is taken for the duration of the call; there must
    // be one slot per shard.
    pub(crate) fn multi_writer(&self, writers: &mut Vec<Option<ShardWriter>>, quorum: i64) -> Result<MultiWriter> {
        if writers.len() != self.data_blocks + self.parity_blocks {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(MultiWriter::new(std::mem::take(writers), quorum))
    }

    // The block loop of Encode: returns the number of bytes read from `src`.
    async fn encode_blocks(&self, ctx: &Ctx, source: &mut (dyn AsyncRead + Send + Unpin), writer: &mut MultiWriter, buffer: &mut [u8]) -> Result<i64> {
        let mut total_: i64 = 0;
        loop {
            // a block that is not full means the source ended inside it
            let n = s3lite_rt::io::read_full_or_end(&mut *source, buffer).await?;
            let eof = n < buffer.len();
            if n == 0 && total_ != 0 {
                // Reached EOF, nothing more to be done.
                break;
            }

            // We take care of the situation where if n == 0 and total_ == 0 by creating empty data and parity files.
            let blocks = self.encode_data(ctx, &buffer[..n])?;
            writer.write_from(ctx, &blocks).await?;

            total_ += n as i64;
            if eof {
                break;
            }
        }
        Ok(total_)
    }
}
