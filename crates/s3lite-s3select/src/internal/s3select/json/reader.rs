//! PORT OF go-src/internal/s3select/json/reader.go (122 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;

use crossbeam_channel::Receiver;
use parking_lot::Mutex as PMutex;

use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::io_eof;
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Limit single document size to 10MiB, 10x the AWS limit:
/// https://docs.aws.amazon.com/AmazonS3/latest/userguide/selecting-content-from-objects.html
pub(crate) const MAX_DOCUMENT_SIZE: u64 = 10 << 20;

/// Reader - JSON record reader for S3Select.
pub struct Reader {
    decoder: jstream::Decoder,
    value_ch: Receiver<Box<jstream::MetaValue>>,
    read_closer: std::sync::Arc<SyncReadCloser>,
}

impl Reader {
    /// Read - reads single record.
    pub fn read_into(&mut self, destination: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let reader = self;
        let Ok(value) = reader.value_ch.recv() else {
            if let Some(err) = reader.decoder.err() {
                return Err(Error::new(err_json_parsing_error(err)));
            }
            return Err(io_eof());
        };

        let kvs: jstream::KVS;
        if value.value_type == jstream::OBJECT {
            // This is a JSON object type (that preserves key
            // order)
            kvs = jstream::kvs_from_value(&value.value);
        } else {
            // To be AWS S3 compatible Select for JSON needs to
            // output non-object JSON as single column value
            // i.e. a map with `_1` as key and value as the
            // non-object.
            kvs = jstream::KVS(vec![jstream::KV { key: "_1".to_string(), value: value.value.clone() }]);
        }

        let mut dst_rec: Box<Record> = match destination {
            Some(destination) => match destination.into_any().downcast::<Record>() {
                Ok(dst_rec) => dst_rec,
                Err(_) => Box::new(Record::default()),
            },
            None => Box::new(Record::default()),
        };
        dst_rec.kvs = kvs;
        dst_rec.select_format = sql::SELECT_FMT_JSON;
        Ok(dst_rec)
    }

    /// Close - closes underlying reader.
    pub fn close(&mut self) -> Result<()> {
        let reader = self;
        // Close the input.
        let error = reader.read_closer.close();
        for _ in reader.value_ch.iter() {
            // Drain values so we don't leak a goroutine.
            // Since we have closed the input, it should fail rather quickly.
        }
        error
    }
}

/// NewReader - creates new JSON reader using readCloser.
pub(crate) fn new_reader(read_closer: Box<dyn IoReadCloser + Send>, _args: &ReaderArgs) -> Reader {
    let read_closer = std::sync::Arc::new(SyncReadCloser { rc: PMutex::new(Some(read_closer)) });
    // io.LimitReader(readCloser, maxDocumentSize)
    let limited = SharedSyncRC(read_closer.clone()).take(MAX_DOCUMENT_SIZE);
    let mut decoder = jstream::new_decoder(Box::new(limited), 0).object_as_kvs().max_depth(100);
    let value_ch = decoder.stream();
    Reader {
        decoder: decoder,
        value_ch: value_ch,
        read_closer: read_closer,
    }
}

/// syncReadCloser will wrap a readcloser and make it safe to call Close while
/// reads are running.
pub(crate) struct SyncReadCloser {
    pub rc: PMutex<Option<Box<dyn IoReadCloser + Send>>>,
}

/// handle that lets the decoder read from a shared syncReadCloser (the Go code shares the pointer).
pub(crate) struct SharedSyncRC(pub std::sync::Arc<SyncReadCloser>);

impl Read for SharedSyncRC {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_into(buffer)
    }
}

impl SyncReadCloser {
    pub fn read_into(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // This ensures that Close will block until Read has completed.
        // This allows another goroutine to close the reader.
        let mut rc = self.rc.lock();
        match rc.as_mut() {
            None => Ok(0), // return 0, io.EOF
            Some(rc) => rc.read(buffer),
        }
    }

    pub fn close(&self) -> Result<()> {
        let mut rc = self.rc.lock();
        if let Some(reader) = rc.as_mut() {
            let error = reader.close();
            *rc = None;
            return error;
        }
        Ok(())
    }
}
