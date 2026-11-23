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
use crate::internal::s3select::select::object_segment_reader_fn::ObjectSegmentReaderFn;

/// ObjectReadSeekCloser implements ReadSeekCloser interface for reading objects.
/// It uses a function that returns a io.ReadCloser for the object.
pub struct ObjectReadSeekCloser {
    pub segment_reader: ObjectSegmentReaderFn,

    pub size: i64, // actual object size regardless of compression/encryption
    pub offset: i64,
    pub reader: Option<Box<dyn IoReadCloser + Send>>,

    // reader can be closed idempotently multiple times
    pub closer_once: std::sync::Once,
    // Error storing reader.Close()
    pub closer_err: Option<s3lite_errkit::Shared>,
}

impl std::io::Seek for ObjectReadSeekCloser {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        let invalid = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, message.to_string());
        self.offset = match pos {
            std::io::SeekFrom::Start(offset) => offset as i64,
            std::io::SeekFrom::Current(offset) => self.offset + offset,
            std::io::SeekFrom::End(offset) => self.size + offset,
        };
        if self.offset < 0 {
            return Err(invalid("seek to invalid negative offset"));
        }
        if self.offset >= self.size {
            return Err(invalid("seek past end of object"));
        }
        if let Some(mut reader) = self.reader.take() {
            let _ = reader.close();
        }
        Ok(self.offset as u64)
    }
}

/// Read call to implement io.Reader
impl Read for ObjectReadSeekCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let rsc = self;
        if rsc.reader.is_none() {
            match (rsc.segment_reader)(rsc.offset) {
                Ok(reader) => rsc.reader = Some(reader),
                Err(err) => return Err(std::io::Error::new(std::io::ErrorKind::Other, err.to_string())),
            }
        }
        rsc.reader.as_mut().unwrap().read(buffer)
    }
}

/// Close call to implement io.Closer. Calling Read/Seek after Close reopens the
/// object for reading and a subsequent Close call is required to ensure
/// resources are freed.
impl IoCloser for ObjectReadSeekCloser {
    fn close(&mut self) -> Result<()> {
        let rsc = self;
        let reader = &mut rsc.reader;
        let closer_err = &mut rsc.closer_err;
        rsc.closer_once.call_once(|| {
            if let Some(mut reader) = reader.take() {
                *closer_err = reader.close().err().map(s3lite_errkit::Shared::new);
            }
        });
        match &rsc.closer_err {
            None => Ok(()),
            Some(error) => Err(error.error()),
        }
    }
}
