use parking_lot::Mutex as PMutex;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::ResponseSink;
use crate::internal::s3select::select::BUF_POOL;
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::Duration;
use std::io::Write;
use tokio::time::{Instant, interval_at};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

/// bytes.Buffer stand-in (only the methods used by s3select).
#[derive(Default, Debug)]
pub(crate) struct BytesBuffer {
    pub buf: Vec<u8>,
    pub off: usize,
}

impl BytesBuffer {
/// bytes.NewBuffer(make([]byte, 0, cap))
    pub(crate) fn with_capacity(cap: usize) -> BytesBuffer {
        BytesBuffer { buf: Vec::with_capacity(cap), off: 0 }
    }

pub fn length(&self) -> usize {
        self.buf.len() - self.off
    }

pub fn bytes(&self) -> &[u8] {
        &self.buf[self.off..]
    }

pub fn next(&mut self, n: usize) -> &[u8] {
        let n = std::cmp::min(n, self.length());
        let start = self.off;
        self.off += n;
        &self.buf[start..start + n]
    }

pub fn reset(&mut self) {
        self.buf.clear();
        self.off = 0;
    }

pub(crate) fn truncate_to(&mut self, n: usize) {
        self.buf.truncate(self.off + n);
    }

pub(crate) fn write_string(&mut self, text: &str) {
        self.buf.extend_from_slice(text.as_bytes());
    }
}

impl std::io::Write for BytesBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
