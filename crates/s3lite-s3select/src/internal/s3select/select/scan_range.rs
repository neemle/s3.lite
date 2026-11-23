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
use crate::internal::s3select::select::scan_range_args::ScanRangeArgs;

/// The part of the object a request reads: from an offset, the last bytes, or a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanRange {
    /// from the byte `start` to the end
    From(u64),
    /// the last `length` bytes
    Suffix(u64),
    /// the bytes `start..=end`
    Between { start: u64, end: u64 },
}

impl ScanRange {
/// Validate the scan range of a request.
    pub(crate) fn new(args: ScanRangeArgs) -> Result<ScanRange> {
        match (args.start, args.end) {
            // This parameter is optional, but when specified, it must not be empty.
            // Ref: https://docs.aws.amazon.com/AmazonS3/latest/API/API_SelectObjectContent.html#AmazonS3-SelectObjectContent-request-ScanRange
            (None, None) => Err(anyhow!("ScanRange: No Start or End specified")),
            (Some(start), None) => Ok(ScanRange::From(start)),
            (None, Some(end)) => Ok(ScanRange::Suffix(end)),
            (Some(start), Some(end)) if start > end => Err(anyhow!("ScanRange: Start cannot be after end")),
            (Some(start), Some(end)) => Ok(ScanRange::Between { start, end }),
        }
    }

/// StartLen returns start offset plus length from range (a negative offset counts from the end, a length of -1
    /// reads to the end).
    pub(crate) fn start_len(&self) -> Result<(i64, i64)> {
        match *self {
            ScanRange::From(start) => {
                let start = start as i64;
                if start < 0 {
                    return Err(anyhow!("ScanRange: Start after EOF"));
                }
                Ok((start, -1))
            }
            ScanRange::Suffix(length) => {
                let length = length as i64;
                if length < 0 {
                    return Err(anyhow!("ScanRange: End bigger than file"));
                }
                Ok((-length, -1))
            }
            ScanRange::Between { start, end } => Ok((start as i64, (end as i64).wrapping_sub(start as i64).wrapping_add(1))),
        }
    }
}
