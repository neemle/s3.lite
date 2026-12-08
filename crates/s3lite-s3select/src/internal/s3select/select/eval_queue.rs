use crate::internal::s3select::errors::RuntimeFault;
use crate::internal::s3select::message::MessageWriter;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::sql;
use crate::internal::s3select::select::constants::{BUF_POOL, MAX_RECORD_SIZE};
use crate::internal::s3select::S3Select;

/// The output records waiting to be sent (the reference keeps a slice with len/cap; the records
/// beyond len are reused later, so this is a fixed-size Vec of `cap` slots plus an explicit
/// length), the message writer they go to and the error the evaluation ends with.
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

// a record could not be marshaled: a panic is returned as it is, other errors end the evaluation
    fn marshal_failed(&mut self, error: Error) -> Result<bool> {
        if s3lite_errkit::find::<_, RuntimeFault>(&error).is_some() {
            return Err(error);
        }
        self.err = Some(error);
        Ok(false)
    }
}
