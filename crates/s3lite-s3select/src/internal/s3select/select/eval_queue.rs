use serde::de::Error as _;
use parking_lot::Mutex as PMutex;
use crate::internal::s3select::errors::{
    GoPanic, as_select_error, err_invalid_compression, err_invalid_compression_format,
    err_invalid_data_source, err_invalid_expression_type, err_invalid_request_parameter,
    err_invalid_scan_range_parameter, err_malformed_xml, err_missing_required_parameter,
    err_object_serialization_conflict,
};
use crate::internal::s3select::message::{BytesBuffer, MessageWriter, ProgressSource, new_message_writer};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use std::sync::{Arc, LazyLock};
use crate::internal::{ResponseSink, bpool, config};
use crate::internal::s3select::{csv, json, parquet, rawbytes, sql};
use crate::pkg::env;
use crate::internal::s3select::progress::{ProgressReader, ProgressReaderHandle, new_progress_reader};
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::select::constants::{BUF_POOL, MAX_RECORD_SIZE};
use crate::internal::s3select::select::s3_select::S3Select;

/// The output records waiting to be sent (Go keeps a slice with len/cap; the records beyond len are
/// reused later, so this is a fixed-size Vec of `cap` slots plus an explicit length), the message
/// writer they go to and the error the evaluation ends with.
pub(super) struct EvalQueue {
    pub(super) writer: Arc<MessageWriter>,
    pub(super) records: Vec<Option<Box<dyn sql::Record>>>,
    pub(super) len: usize,
    pub(super) cap: usize,
    pub(super) err: Option<Error>,
}

impl EvalQueue {
pub(super) fn new(writer: Arc<MessageWriter>, cap: usize) -> EvalQueue {
        EvalQueue { writer, records: (0..cap).map(|_| None).collect(), len: 0, cap, err: None }
    }

pub(super) fn push(&mut self, record: Box<dyn sql::Record>) {
        self.records[self.len] = Some(record);
        self.len += 1;
    }

/// Marshals the queued records and sends them as one message; false when the evaluation has to stop
    /// (the reason is in `err` or the client was told already).
    pub(super) async fn flush(&mut self, s3_select: &S3Select) -> Result<bool> {
        let mut buffer = BUF_POOL.get_value();
        buffer.reset();

        // Index loop: a slice iterator over `dyn Record` (Send, not Sync) must not live across the await below.
        for qi in 0..self.len {
            let output_record = self.records[qi].as_ref().expect("a record of the queue");
            let before = buffer.length();
            if let Err(error) = s3_select.marshal(&mut buffer, output_record.as_ref()) {
                BUF_POOL.put(buffer);
                return self.marshal_failed(error);
            }
            if buffer.length() - before > MAX_RECORD_SIZE {
                let _ = self.writer.finish_with_error("OverMaxRecordSize", "The length of a record in the input or result is greater than maxCharsPerRecord of 1 MB.").await;
                BUF_POOL.put(buffer);
                return Ok(false);
            }
        }

        if self.writer.send_record(buffer).await.is_err() {
            // FIXME: log this error.
            self.err = None;
            return Ok(false);
        }
        self.len = 0;
        Ok(true)
    }

// a record could not be marshaled: a Go panic is returned as it is, other errors end the evaluation
    fn marshal_failed(&mut self, error: Error) -> Result<bool> {
        if s3lite_errkit::find::<_, GoPanic>(&error).is_some() {
            return Err(error);
        }
        self.err = Some(error);
        Ok(false)
    }
}
