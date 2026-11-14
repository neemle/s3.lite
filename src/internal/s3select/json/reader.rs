//! PORT OF go-src/internal/s3select/json/reader.go (122 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;

use crossbeam_channel::Receiver;
use parking_lot::Mutex as PMutex;

use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::io_EOF;
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Limit single document size to 10MiB, 10x the AWS limit:
/// https://docs.aws.amazon.com/AmazonS3/latest/userguide/selecting-content-from-objects.html
pub const maxDocumentSize: u64 = 10 << 20;

/// Reader - JSON record reader for S3Select.
pub struct Reader {
    args: ReaderArgs,
    decoder: jstream::Decoder,
    valueCh: Receiver<Box<jstream::MetaValue>>,
    readCloser: std::sync::Arc<syncReadCloser>,
}

impl Reader {
    /// Read - reads single record.
    pub fn Read(&mut self, dst: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let r = self;
        let v = match r.valueCh.recv() {
            Ok(v) => v,
            Err(_) => {
                if let Some(err) = r.decoder.Err() {
                    return Err(Error::new(errJSONParsingError(err)));
                }
                return Err(io_EOF());
            }
        };

        let kvs: jstream::KVS;
        if v.ValueType == jstream::Object {
            // This is a JSON object type (that preserves key
            // order)
            kvs = jstream::KVSFromValue(&v.Value);
        } else {
            // To be AWS S3 compatible Select for JSON needs to
            // output non-object JSON as single column value
            // i.e. a map with `_1` as key and value as the
            // non-object.
            kvs = jstream::KVS(vec![jstream::KV { Key: "_1".to_string(), Value: v.Value.clone() }]);
        }

        let mut dstRec: Box<Record> = match dst {
            Some(dst) => match dst.into_any().downcast::<Record>() {
                Ok(dstRec) => dstRec,
                Err(_) => Box::new(Record::default()),
            },
            None => Box::new(Record::default()),
        };
        dstRec.KVS = kvs;
        dstRec.SelectFormat = sql::SelectFmtJSON;
        Ok(dstRec)
    }

    /// Close - closes underlying reader.
    pub fn Close(&mut self) -> Result<()> {
        let r = self;
        // Close the input.
        let err = r.readCloser.Close();
        for _ in r.valueCh.iter() {
            // Drain values so we don't leak a goroutine.
            // Since we have closed the input, it should fail rather quickly.
        }
        err
    }
}

/// NewReader - creates new JSON reader using readCloser.
pub fn NewReader(readCloser: Box<dyn IoReadCloser + Send>, args: &ReaderArgs) -> Reader {
    let readCloser = std::sync::Arc::new(syncReadCloser { rc: PMutex::new(Some(readCloser)) });
    // io.LimitReader(readCloser, maxDocumentSize)
    let limited = SharedSyncRC(readCloser.clone()).take(maxDocumentSize);
    let mut d = jstream::NewDecoder(Box::new(limited), 0).ObjectAsKVS().MaxDepth(100);
    let valueCh = d.Stream();
    Reader {
        args: args.clone(),
        decoder: d,
        valueCh: valueCh,
        readCloser: readCloser,
    }
}

/// syncReadCloser will wrap a readcloser and make it safe to call Close while
/// reads are running.
pub struct syncReadCloser {
    pub rc: PMutex<Option<Box<dyn IoReadCloser + Send>>>,
}

/// handle that lets the decoder read from a shared syncReadCloser (the Go code shares the pointer).
pub struct SharedSyncRC(pub std::sync::Arc<syncReadCloser>);

impl Read for SharedSyncRC {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.0.Read(p)
    }
}

impl syncReadCloser {
    pub fn Read(&self, p: &mut [u8]) -> std::io::Result<usize> {
        // This ensures that Close will block until Read has completed.
        // This allows another goroutine to close the reader.
        let mut rc = self.rc.lock();
        match rc.as_mut() {
            None => Ok(0), // return 0, io.EOF
            Some(rc) => rc.read(p),
        }
    }

    pub fn Close(&self) -> Result<()> {
        let mut rc = self.rc.lock();
        if let Some(r) = rc.as_mut() {
            let err = r.Close();
            *rc = None;
            return err;
        }
        Ok(())
    }
}
