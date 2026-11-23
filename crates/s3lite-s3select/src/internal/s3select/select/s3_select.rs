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
use crate::internal::s3select::select::record_reader::RecordReader;
use crate::internal::s3select::select::read_closer::stats_of;
use crate::internal::s3select::select::output_format::OutputFormat;
use crate::internal::s3select::select::step::Step;
use crate::internal::s3select::select::row_flow::RowFlow;
use crate::internal::s3select::select::eval_queue::EvalQueue;

/// One run of a select request over an object: reads the records, evaluates the statement and writes the answer.
pub struct S3Select {
    // Go shares *S3Select across goroutines. The parsed statement caches evaluation state in RefCells and the record
    // reader is `Send` only: both sit behind a Mutex, which is `Sync` for any `Send` value. They are only used through
    // `&mut S3Select` (`Mutex::get_mut`, no locking).
    pub(super) statement: PMutex<sql::SelectStatement>,
    pub(super) output: OutputFormat,
    pub(super) progress_enabled: bool,
    /// None for Parquet, which is read whole
    pub(super) progress_reader: Option<Arc<ProgressReader>>,
    pub(super) record_reader: PMutex<Box<dyn RecordReader>>,
}

impl S3Select {
pub(crate) fn output_record(&self) -> Box<dyn sql::Record> {
        match self.output {
            OutputFormat::Csv(_) => Box::new(csv::new_record()),
            OutputFormat::Json(_) => Box::new(json::new_record(sql::SELECT_FMT_JSON)),
        }
    }

pub(crate) fn get_progress(&self) -> (i64, i64) {
        stats_of(&self.progress_reader)
    }

pub(crate) fn marshal(&self, buffer: &mut BytesBuffer, record: &dyn sql::Record) -> Result<()> {
        let start = buffer.length();
        let res = match &self.output {
            OutputFormat::Csv(args) => Self::marshal_csv(buffer, record, args),
            OutputFormat::Json(args) => {
                Self::marshal_json(buffer, record, args);
                Ok(())
            }
        };
        // a CSV field keeps the bytes of a string that is not UTF-8 (JSON output has written U+FFFD for them already)
        if matches!(self.output, OutputFormat::Csv(_))
            && let Some(fixed) = rawbytes::restore(&buffer.bytes()[start..])
        {
            buffer.truncate_to(start);
            std::io::Write::write_all(buffer, &fixed).ok();
        }
        res
    }

fn marshal_csv(buffer: &mut BytesBuffer, record: &dyn sql::Record, args: &csv::WriterArgs) -> Result<()> {
        record.write_csv(&mut buffer.buf, Self::csv_write_opts(args)?)?;
        // the record ends with a newline: the delimiter of the output takes its place
        buffer.truncate_to(buffer.length() - 1);
        buffer.write_string(&args.record_delimiter);

        Ok(())
    }

fn csv_write_opts(args: &csv::WriterArgs) -> Result<sql::WriteCSVOpts> {
        // Go indexes []rune(arg)[0] here: an empty delimiter is a runtime panic (index out of range)
        let Some(field_delimiter) = args.field_delimiter else {
            return Err(Error::new(GoPanic("runtime error: index out of range [0] with length 0".to_string())));
        };
        Ok(sql::WriteCSVOpts {
            field_delimiter,
            quote: args.quote_character,
            quote_escape: args.quote_escape_character,
            always_quote: args.always_quote,
        })
    }

fn marshal_json(buffer: &mut BytesBuffer, record: &dyn sql::Record, args: &json::WriterArgs) {
        record.write_json(&mut buffer.buf);
        // Trim trailing newline from non-simd output
        buffer.truncate_to(buffer.length() - 1);
        buffer.write_string(&args.record_delimiter);
    }
}

impl S3Select {
/// Evaluate - filters and sends records read from opened reader as per select statement to http response writer.
    ///
    /// Returns the Go runtime panic the evaluation hit, if any: Go's recover handler answers it with a 500 before the
    /// response stream started, which the caller has to do here.
    pub async fn evaluate(&mut self, w: Arc<PMutex<ResponseSink>>) -> Result<()> {
        let writer = new_message_writer(w, self.progress_func());

        // Create queue based on the type.
        let queue_cap: usize = if self.statement.lock().is_aggregated() { 1 } else { 100 };
        let mut queue = EvalQueue::new(writer, queue_cap);

        loop {
            match self.eval_step(&mut queue).await? {
                Step::Continue => {}
                Step::Break => break,
                Step::Return => return Ok(()),
            }
        }
        self.finish_with_pending_error(&mut queue).await
    }

// the function that reports the bytes scanned and processed so far (None when progress is not requested)
    pub(super) fn progress_func(&self) -> Option<Box<dyn ProgressSource>> {
        if !self.progress_enabled {
            return None;
        }
        Some(Box::new(self.progress_reader.clone()))
    }

// one pass of the evaluation loop: reads a record, evaluates it and sends the output when the queue is full
    async fn eval_step(&mut self, queue: &mut EvalQueue) -> Result<Step> {
        if self.statement.lock().limit_reached() {
            // (the records of the queue were marshaled where the limit was reached, a Go panic would have ended the evaluation there: this flush cannot carry one)
            if queue.flush(self).await.is_ok_and(|sent| sent) {
                self.finish_writer(queue).await;
            }
            return Ok(Step::Break);
        }

        let rec = match self.record_reader.get_mut().read_into() {
            Err(error) => return self.finish_at_end_of_input(queue, error).await,
            Ok(record) => record,
        };
        queue.err = None;

        let input_records = match self.statement.get_mut().eval_from(rec) {
            Ok(records) => records,
            Err(error) => {
                queue.err = Some(error);
                return Ok(Step::Break);
            }
        };

        for input_record in input_records.into_iter() {
            match self.eval_row(queue, input_record).await? {
                RowFlow::Next => {}
                RowFlow::SkipRows => break,
                RowFlow::StopAll => return Ok(Step::Break),
                RowFlow::Return => return Ok(Step::Return),
            }
        }
        Ok(Step::Continue)
    }

// reading failed: at the end of the input the aggregated result (if any) and the remaining
    // records are sent and the stream is finished, any other error ends the evaluation.
    async fn finish_at_end_of_input(&mut self, queue: &mut EvalQueue, error: Error) -> Result<Step> {
        queue.err = Some(error);
        if !s3lite_errkit::is_stream_end(queue.err.as_ref().unwrap()) {
            return Ok(Step::Break);
        }

        if self.statement.lock().is_aggregated() {
            let output_record = self.output_record();
            match self.statement.get_mut().aggregate_result(output_record) {
                Ok(output) => queue.push(output),
                Err(error) => {
                    queue.err = Some(error);
                    return Ok(Step::Break);
                }
            }
        }

        if queue.flush(self).await? {
            let (scanned, processed) = self.get_progress();
            // FIXME: log the error of Finish.
            let _ = queue.writer.finish(scanned, processed).await;
            queue.err = None;
        }
        Ok(Step::Break)
    }

// finishes the response stream with the statistics so far
    async fn finish_writer(&self, queue: &mut EvalQueue) {
        let (scanned, processed) = self.get_progress();
        // FIXME: log the error of Finish.
        let _ = queue.writer.finish(scanned, processed).await;
    }

// evaluates one input row: aggregates it, or adds its output record to the queue (sent once the queue is full)
    // (the input record is owned: a `&dyn Record` is not Send and must not live across the awaits below)
    async fn eval_row(&mut self, queue: &mut EvalQueue, input_record: Box<dyn sql::Record>) -> Result<RowFlow> {
        if self.statement.lock().is_aggregated() {
            if let Err(error) = self.statement.get_mut().aggregate_row(input_record.as_ref()) {
                queue.err = Some(error);
                return Ok(RowFlow::StopAll);
            }
            return Ok(RowFlow::Next);
        }

        // We will attempt to reuse the records in the table.
        // The type of these should not change.
        // The queue should always have at least one entry left for this to work.
        let output_record = self.next_output_record(queue);
        let output_record = match self.statement.get_mut().evaluate(input_record.as_ref(), output_record) {
            Ok(output) => {
                queue.err = None;
                output
            }
            Err(error) => {
                queue.err = Some(error);
                None
            }
        };
        let Some(output_record) = output_record else {
            // This should not be written.
            // Remove it from the queue.
            queue.len -= 1;
            return Ok(if queue.err.is_some() { RowFlow::StopAll } else { RowFlow::Next });
        };

        queue.records[queue.len - 1] = Some(output_record);
        self.send_full_queue(queue).await
    }

// takes the next slot of the queue: its record is reused when it has one, a new one is created otherwise
    fn next_output_record(&self, queue: &mut EvalQueue) -> Box<dyn sql::Record> {
        queue.len += 1;
        match queue.records[queue.len - 1].take() {
            Some(mut record) => {
                // If the output record is already set, we reuse it.
                record.reset();
                record
            }
            // Create new one
            None => self.output_record(),
        }
    }

// sends the queue when the limit of the statement is reached (ending the evaluation) or the queue is full
    async fn send_full_queue(&mut self, queue: &mut EvalQueue) -> Result<RowFlow> {
        if self.statement.lock().limit_reached() {
            if !queue.flush(self).await? {
                return Ok(RowFlow::SkipRows);
            }
            self.finish_writer(queue).await;
            return Ok(RowFlow::Return);
        }

        if queue.len < queue.cap {
            return Ok(RowFlow::Next);
        }

        if !queue.flush(self).await? {
            return Ok(RowFlow::StopAll);
        }
        Ok(RowFlow::Next)
    }

// the evaluation ended with an error: send the records that are left, then the error to the client
    async fn finish_with_pending_error(&self, queue: &mut EvalQueue) -> Result<()> {
        let Some(select_err) = queue.err.take() else { return Ok(()) };
        if queue.len > 0 && !queue.flush(self).await? {
            return Ok(());
        }

        // var serr SelectError; errors.As(selectErr, &serr)
        if let Some((code, message, _)) = as_select_error(&select_err) {
            let _ = queue.writer.finish_with_error(&code, &message).await;
            return Ok(());
        }
        let _ = queue.writer.finish_with_error("InternalError", &select_err.to_string()).await;
        Ok(())
    }

/// Close - closes opened S3 object.
    pub fn close(&mut self) -> Result<()> {
        self.record_reader.get_mut().close()
    }
}
