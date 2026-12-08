use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::parquet;
use crate::internal::s3select::progress::ProgressReader;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::select::RecordReader;
use crate::internal::s3select::select::CompressionType;
use crate::internal::s3select::SelectRequest;
use crate::internal::s3select::select::ReadSeekCloser;
use crate::internal::s3select::select::LimitedReader;
use crate::internal::s3select::select::LimitedReadCloser;
use crate::internal::s3select::select::ObjectSegmentReaderFn;
use crate::internal::s3select::ObjectReadSeekCloser;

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
    // xml.NewDecoder(r).Decode(s3Select) -> S3Select.UnmarshalXML, over the encoding/xml token stream
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    SelectRequest::from_sub(super::request_xml::decode_request(&data)?)
}

/// bzip2.StructuralError / compressor sentinel errors (gzip.ErrHeader, gzip.ErrChecksum, s2.ErrCorrupt, zstd.Err*, lz4.Err*).
/// The gzip and zstd readers report `CompErr` values with the reference's identity: only the sentinels lists count. pbzip2
/// never returns a stdlib bzip2.StructuralError, so a BZIP2 error is never one. The s2 / snappy / lz4 codecs report io::Error
/// kinds.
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
