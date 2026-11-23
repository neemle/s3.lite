use s3lite_msgp as msgp;
use s3lite_s2 as s2;
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_types::cmd::{meta_data_pool_get, meta_data_pool_put};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{Receiver, Sender};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use futures::future::BoxFuture;
use crate::cmd::metacache_stream::metacache_stream_functions::{mcs_eof, mcs_eof_to_unexpected, mcs_is_eof, mcs_unexpected_eof};
use crate::cmd::metacache_stream::metacache_msgp_reader::MetacacheMsgpReader;

// metacacheReader allows reading a cache stream.
pub struct MetacacheReader {
    pub(crate) mr: MetacacheMsgpReader,
    pub current: MetaCacheEntry,
    pub err: Option<s3lite_errkit::Shared>, // stateful error
    pub closer: Option<Box<dyn FnOnce() + Send>>,
    // creator: true while the version header has not been read yet.
    pub creator: bool,
}

impl MetacacheReader {
// creator (closure in Go): read and verify the stream version.
    pub(super) fn run_creator(&mut self) -> Result<()> {
        let byte = self.mr.read_byte()?;
        match byte {
            1 | 2 => {}
            _ => {
                return Err(anyhow!("metacacheReader: Unknown version: {byte}"));
            }
        }
        Ok(())
    }

pub(crate) fn check_init(&mut self) {
        if !self.creator {
            return;
        }
        self.err = self.run_creator().err().map(s3lite_errkit::Shared::new);
        self.creator = false;
    }

// setErr stores the stateful error and returns a copy of it.
    pub(super) fn set_err(&mut self, error: Error) -> Error {
        let shared = s3lite_errkit::Shared::new(error);
        let shared_error = shared.error();
        self.err = Some(shared);
        shared_error
    }

// storedError is a copy of the stateful error, if there is one.
    pub(super) fn stored_error(&self) -> Option<Error> {
        self.err.as_ref().map(s3lite_errkit::Shared::error)
    }

// record stores the stateful error (or clears it) and hands the error back to the caller.
    pub(super) fn record(&mut self, err: Option<Error>) -> Option<Error> {
        let shared = err.map(s3lite_errkit::Shared::new);
        let out = shared.as_ref().map(s3lite_errkit::Shared::error);
        self.err = shared;
        out
    }

// moreEnd handles the `if more, err := ReadBool(); !more { switch err {...} }` pattern.
    // nil -> io.EOF, io.EOF -> io.ErrUnexpectedEOF (both stored in r.err); others are stored only if setOther.
    pub(super) fn more_end(&mut self, err: Option<Error>, set_other: bool) -> Error {
        match err {
            None => self.set_err(mcs_eof()),
            Some(error) if mcs_is_eof(&error) => self.set_err(mcs_unexpected_eof()),
            Some(error) => {
                if set_other {
                    self.set_err(error)
                } else {
                    error
                }
            }
        }
    }

// expectMore consumes the marker that tells whether another entry follows; its end is an error
    // (see moreEnd).
    pub(super) fn expect_more(&mut self, set_other: bool) -> Result<()> {
        let (more, error) = self.mr.read_bool();
        if more {
            return Ok(());
        }
        Err(self.more_end(error, set_other))
    }

// readName reads the name of an entry; the stateful error is set when that fails.
    pub(super) fn read_name(&mut self) -> Result<String> {
        match self.mr.read_string() {
            Ok(name) => Ok(name),
            Err(error) => Err(self.set_err(mcs_eof_to_unexpected(error))),
        }
    }

// readMetadata reads the metadata of an entry into the scratch buffer.
    pub(super) fn read_metadata(&mut self, scratch: Vec<u8>) -> (Vec<u8>, Option<Error>) {
        let (md, err) = self.mr.read_bytes(scratch);
        (md, err.map(mcs_eof_to_unexpected))
    }

// skipValue skips the next msgp value of the stream.
    pub(super) fn skip_value(&mut self) -> Result<()> {
        if let Err(error) = self.mr.skip() {
            return Err(self.set_err(mcs_eof_to_unexpected(error)));
        }
        Ok(())
    }

// readEntryNamed reads the name and the metadata of the next entry, reusing the scratch buffer.
    // io.EOF is returned, without being stored, when the name does not have the prefix.
    pub(super) fn read_entry_named(&mut self, prefix: &str, scratch: Vec<u8>) -> Result<MetaCacheEntry> {
        let mut meta = MetaCacheEntry { name: self.read_name()?, ..Default::default() };
        if !meta.has_prefix(prefix) {
            let _ = self.mr.r_skip(1);
            return Err(mcs_eof());
        }
        let (md, error) = self.read_metadata(scratch);
        meta.metadata = md;
        if let Some(error) = error {
            return Err(self.set_err(error));
        }
        Ok(meta)
    }

// readPooledEntry reads the next entry into a buffer of the metadata pool, which an empty one is returned to.
    pub(super) fn read_pooled_entry(&mut self, prefix: &str) -> Result<MetaCacheEntry> {
        let mut meta = self.read_entry_named(prefix, meta_data_pool_get())?;
        if meta.metadata.is_empty() {
            meta_data_pool_put(std::mem::take(&mut meta.metadata));
        }
        Ok(meta)
    }

// readEntryUnpooled reads the next entry into a new buffer.
    pub(super) fn read_entry_unpooled(&mut self) -> Result<MetaCacheEntry> {
        self.read_entry_named("", Vec::new())
    }

// peek will return the name of the next object.
    // Will return io.EOF if there are no more objects.
    // Should be used sparingly.
    pub fn peek(&mut self) -> Result<MetaCacheEntry> {
        self.check_init();
        if let Some(error) = self.stored_error() {
            return Err(error);
        }
        if self.current.name != "" {
            return Ok(self.current.clone());
        }
        self.expect_more(true)?;
        self.current.name = self.read_name()?;
        let scratch = std::mem::take(&mut self.current.metadata);
        let (md, error) = self.read_metadata(scratch);
        self.current.metadata = md;
        match self.record(error) {
            None => Ok(self.current.clone()),
            Some(error) => Err(error),
        }
    }

// next will read one entry from the stream.
    // Generally not recommended for fast operation.
    pub fn next(&mut self) -> Result<MetaCacheEntry> {
        self.check_init();
        if let Some(error) = self.stored_error() {
            return Err(error);
        }
        let mut entry = MetaCacheEntry::default();
        if self.current.name != "" {
            entry.name = std::mem::take(&mut self.current.name);
            entry.metadata = std::mem::take(&mut self.current.metadata);
            return Ok(entry);
        }
        self.expect_more(true)?;
        entry.name = self.read_name()?;
        let (md, error) = self.read_metadata(meta_data_pool_get());
        entry.metadata = md;
        if entry.metadata.is_empty() {
            meta_data_pool_put(std::mem::take(&mut entry.metadata));
        }
        match self.record(error) {
            None => Ok(entry),
            Some(error) => Err(error),
        }
    }

// next will read one entry from the stream.
    // Generally not recommended for fast operation.
    pub fn next_eof(&mut self) -> bool {
        self.check_init();
        if let Some(error) = &self.err {
            return mcs_is_eof(error);
        }
        if self.current.name != "" {
            return false;
        }
        let result = self.peek();
        if let Err(error) = result {
            let eof = mcs_is_eof(&error);
            self.err = Some(s3lite_errkit::Shared::new(error));
            return eof;
        }
        false
    }

// forwardTo will forward to the first entry that is >= s.
    // Will return io.EOF if end of stream is reached without finding any.
    pub fn forward_to(&mut self, text: &str) -> Result<()> {
        self.check_init();
        if let Some(error) = self.stored_error() {
            return Err(error);
        }

        if text == "" {
            return Ok(());
        }
        if self.current.name != "" {
            if self.current.name.as_str() >= text {
                return Ok(());
            }
            self.current.name = String::new();
            self.current.metadata = Vec::new();
        }
        // temporary name buffer.
        let mut temporary: Vec<u8> = Vec::with_capacity(256);
        loop {
            self.expect_more(true)?;
            // Read name without allocating more than 1 buffer.
            self.read_name_into(&mut temporary)?;
            if temporary.as_slice() >= text.as_bytes() {
                return self.take_forwarded_entry(&temporary);
            }
            // Skip metadata
            self.skip_value()?;
        }
    }

// readNameInto reads the name of an entry into tmp without allocating more than 1 buffer.
    pub(super) fn read_name_into(&mut self, temporary: &mut Vec<u8>) -> Result<()> {
        let size = match self.mr.read_string_header() {
            Ok(size) => size,
            Err(error) => return Err(self.set_err(mcs_eof_to_unexpected(error))),
        };
        if let Err(error) = self.mr.r_read_full_capped(temporary, size as usize) {
            return Err(self.set_err(mcs_eof_to_unexpected(error)));
        }
        Ok(())
    }

// takeForwardedEntry makes the entry with the given name, whose metadata is next on the stream, the current one.
    pub(super) fn take_forwarded_entry(&mut self, name: &[u8]) -> Result<()> {
        self.current.name = String::from_utf8_lossy(name).to_string();
        let (md, error) = self.read_metadata(Vec::new());
        self.current.metadata = md;
        self.err = error.map(s3lite_errkit::Shared::new);
        self.stored_error().map_or(Ok(()), Err)
    }
}
