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
use crate::internal::s3select::select::compression_type::CompressionType;
use crate::internal::s3select::select::select_request::SelectRequest;
use crate::internal::s3select::select::read_seek_closer::ReadSeekCloser;
use crate::internal::s3select::select::limited_reader::LimitedReader;
use crate::internal::s3select::select::limited_read_closer::LimitedReadCloser;
use crate::internal::s3select::select::object_segment_reader_fn::ObjectSegmentReaderFn;
use crate::internal::s3select::select::object_read_seek_closer::ObjectReadSeekCloser;

// newParquetReader opens the Parquet input.
pub(crate) fn new_parquet_reader(rsc: Box<dyn ReadSeekCloser>) -> Result<Box<dyn RecordReader>> {
    Ok(Box::new(parquet::new_parquet_reader(rsc)?))
}

/// The bytes scanned and processed so far, (-1, -1) when the input does not count them.
pub(crate) fn stats_of(progress_reader: &Option<Arc<ProgressReader>>) -> (i64, i64) {
    match progress_reader {
        Some(progress_reader) => progress_reader.stats(),
        None => (-1, -1),
    }
}

/// NewS3Select - creates new SelectRequest by given request XML reader.
pub fn new_s3_select(reader: &mut dyn Read) -> Result<SelectRequest> {
    // xml.NewDecoder(r).Decode(s3Select) -> S3Select.UnmarshalXML, over the Go encoding/xml token stream
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    SelectRequest::from_sub(super::request_xml::decode_request(&data)?)
}

/// bzip2.StructuralError / compressor sentinel errors (gzip.ErrHeader, gzip.ErrChecksum, s2.ErrCorrupt, zstd.Err*, lz4.Err*).
/// The gzip and zstd readers report `CompErr` values with Go's identity: only the sentinels select.go lists count. pbzip2 never
/// returns a stdlib bzip2.StructuralError, so a BZIP2 error is never one. The s2 / snappy / lz4 codecs report io::Error kinds.
pub(super) fn errors_is_compressor_err(err: &Error, comp: CompressionType) -> bool {
    for cause in err.chain() {
        if let Some(ce) = s3lite_errkit::find::<_, CompErr>(&cause) {
            return ce.is_listed_sentinel();
        }
        let Some(ioe) = s3lite_errkit::find::<_, std::io::Error>(&cause) else { continue };
        if matches!(comp, CompressionType::Gzip | CompressionType::Zstd | CompressionType::Bzip2) {
            continue;
        }
        match ioe.kind() {
            std::io::ErrorKind::InvalidData | std::io::ErrorKind::InvalidInput | std::io::ErrorKind::UnexpectedEof => return true,
            _ => {}
        }
    }
    false
}

/// The position a scan range starts at: from the start of the input, or from its end for a negative offset.
pub(crate) fn scan_start(offset: i64) -> std::io::SeekFrom {
    if offset < 0 {
        std::io::SeekFrom::End(offset)
    } else {
        std::io::SeekFrom::Start(offset as u64)
    }
}

pub(crate) fn new_limited_read_closer(reader: Box<dyn IoReadCloser + Send>, n: i64) -> LimitedReadCloser {
    LimitedReadCloser {
        limited_reader: LimitedReader { reader: reader, n: n },
    }
}

/// NewObjectReadSeekCloser creates a new ObjectReadSeekCloser.
pub fn new_object_read_seek_closer(segment_reader: ObjectSegmentReaderFn, actual_size: i64) -> ObjectReadSeekCloser {
    ObjectReadSeekCloser {
        segment_reader,
        size: actual_size,
        offset: 0,
        reader: None,
        closer_once: std::sync::Once::new(),
        closer_err: None,
    }
}
