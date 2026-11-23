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
use crate::internal::s3select::select::read_closer::{errors_is_compressor_err, new_limited_read_closer, new_parquet_reader, scan_start};
use crate::internal::s3select::select::compression_type::CompressionType;
use crate::internal::s3select::select::constants::PARQUET_SUPPORT;
use crate::internal::s3select::select::input_format::InputFormat;
use crate::internal::s3select::select::input_serialization::InputSerialization;
use crate::internal::s3select::select::output_serialization::OutputSerialization;
use crate::internal::s3select::select::request_progress::RequestProgress;
use crate::internal::s3select::select::scan_range::ScanRange;
use crate::internal::s3select::select::sub_s3_select::SubS3Select;
use crate::internal::s3select::select::s3_select::S3Select;
use crate::internal::s3select::select::read_seek_closer::ReadSeekCloser;
use crate::internal::s3select::select::shared_read_seek_closer::SharedReadSeekCloser;

/// S3Select - filters the contents on a simple structured query language (SQL) statement. This is the request, parsed
/// and validated: it represents elements inside <SelectRequest/> in request XML specified in detail at
/// https://docs.aws.amazon.com/AmazonS3/latest/API/RESTObjectSELECTContent.html. It is immutable and can be shared;
/// `open` starts one run of it over an object.
pub struct SelectRequest {
    pub expression: String,
    pub expression_type: String,
    /// the parsed expression: the statement keeps the state of its evaluation, so a run starts from a copy of it
    pub(super) statement: PMutex<sql::SelectStatement>,
    pub(super) input: InputSerialization,
    pub(super) output: OutputSerialization,
    pub(super) progress: RequestProgress,
    pub(super) scan_range: Option<ScanRange>,
}

impl SelectRequest {
/// Validates the decoded request: scan range, expression type, both serializations and the SQL.
    pub fn from_sub(parsed_s3_select: SubS3Select) -> Result<SelectRequest> {
        let scan_range = match parsed_s3_select.scan_range {
            Some(args) => Some(ScanRange::new(args).map_err(|error| err_invalid_scan_range_parameter(Some(error)))?),
            None => None,
        };
        let expression_type = parsed_s3_select.expression_type.to_lowercase();
        if expression_type != "sql" {
            return Err(err_invalid_expression_type(Some(anyhow!("invalid expression type '{expression_type}'"))).into());
        }

        let Some(input) = parsed_s3_select.input else {
            return Err(err_missing_required_parameter(Some(anyhow!("InputSerialization must be provided"))).into());
        };
        let Some(output) = parsed_s3_select.output else {
            return Err(err_missing_required_parameter(Some(anyhow!("OutputSerialization must be provided"))).into());
        };

        let statement = sql::parse_select_statement(&parsed_s3_select.expression)?;

        Ok(SelectRequest {
            expression: parsed_s3_select.expression,
            expression_type,
            statement: PMutex::new(statement),
            input,
            output,
            progress: parsed_s3_select.progress,
            scan_range,
        })
    }

/// Open - opens S3 object by using callback for SQL selection query: one run of the request over the object.
    /// Currently CSV, JSON and Apache Parquet formats are supported.
    pub fn open(&self, rsc: Box<dyn ReadSeekCloser>) -> Result<S3Select> {
        // The statement keeps the state of its evaluation, so every run has its own.
        let statement = self.statement.lock().clone();
        let (offset, length) = match &self.scan_range {
            Some(range) => range.start_len()?,
            None => (0, -1),
        };
        let start = scan_start(offset);
        let (record_reader, progress_reader) = match &self.input.format {
            InputFormat::Csv(args) => self.open_csv(rsc, start, length, args)?,
            InputFormat::Json(args) => self.open_json(rsc, start, length, args)?,
            InputFormat::Parquet(_) => (self.open_parquet(rsc, offset, length)?, None),
        };
        Ok(S3Select {
            statement: PMutex::new(statement),
            output: self.output.format.clone(),
            progress_enabled: self.progress.enabled,
            progress_reader,
            record_reader: PMutex::new(record_reader),
        })
    }

// the scan range of the input, decompressed and counted for the progress statistics
    fn open_progress_reader(&self, mut rsc: Box<dyn ReadSeekCloser>, start: std::io::SeekFrom, length: i64) -> Result<Arc<ProgressReader>> {
        std::io::Seek::seek(&mut rsc, start)?;
        let shared = Arc::new(PMutex::new(rsc));
        let mut rc: Box<dyn IoReadCloser + Send> = Box::new(SharedReadSeekCloser(shared.clone()));
        if length != -1 {
            rc = Box::new(new_limited_read_closer(rc, length));
        }

        new_progress_reader(rc, self.input.compression_type).inspect_err(|_| {
            let _ = shared.lock().close();
        })
    }

fn open_csv(&self, rsc: Box<dyn ReadSeekCloser>, start: std::io::SeekFrom, length: i64, args: &csv::ReaderArgs) -> Result<(Box<dyn RecordReader>, Option<Arc<ProgressReader>>)> {
        let progress_reader = self.open_progress_reader(rsc, start, length)?;
        match csv::new_reader(Box::new(ProgressReaderHandle(progress_reader.clone())), args) {
            Ok(reader) => Ok((Box::new(reader), Some(progress_reader))),
            Err(error) => Err(self.close_after_csv_reader_error(&progress_reader, error)),
        }
    }

// The CSV reader could not be created: closes all reader resources opened so far and returns
    // the error to report (compressor errors become InvalidCompressionFormat errors).
    fn close_after_csv_reader_error(&self, progress_reader: &ProgressReader, err: Error) -> Error {
        // Close all reader resources opened so far.
        let _ = progress_reader.close();

        // the compressor sentinels can only come from a compressor: never for CompressionType NONE
        if self.input.compression_type != CompressionType::None && errors_is_compressor_err(&err, self.input.compression_type) {
            return err_invalid_compression(Some(err), self.input.compression_type).into();
        }
        err
    }

fn open_json(&self, rsc: Box<dyn ReadSeekCloser>, start: std::io::SeekFrom, length: i64, args: &json::ReaderArgs) -> Result<(Box<dyn RecordReader>, Option<Arc<ProgressReader>>)> {
        let progress_reader = self.open_progress_reader(rsc, start, length)?;
        let input = Box::new(ProgressReaderHandle(progress_reader.clone()));
        let record_reader: Box<dyn RecordReader> = match args.content_type {
            // PReader enforces the S3 Select per-record size limit while splitting lines.
            json::JsonType::Lines => Box::new(json::new_p_reader(input)),
            // Document mode.
            json::JsonType::Document => Box::new(json::new_reader(input)),
        };
        Ok((record_reader, Some(progress_reader)))
    }

fn open_parquet(&self, rsc: Box<dyn ReadSeekCloser>, offset: i64, length: i64) -> Result<Box<dyn RecordReader>> {
        if !*PARQUET_SUPPORT {
            return Err(anyhow!("parquet format parsing not enabled on server"));
        }
        if offset != 0 || length != -1 {
            // Offsets do not make sense in parquet files.
            return Err(anyhow!("parquet format does not support offsets"));
        }
        new_parquet_reader(rsc)
    }
}
