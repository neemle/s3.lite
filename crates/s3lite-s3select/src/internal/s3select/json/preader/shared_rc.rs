use parking_lot::Mutex as PMutex;
use std::io::Read;
use std::sync::Arc;
use crate::internal::ioutil::IoReadCloser;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Shared handle to the raw input.
pub(super) struct SharedRC(pub(super) Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedRC {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}
