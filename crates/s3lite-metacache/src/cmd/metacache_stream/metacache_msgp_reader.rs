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
use crate::cmd::metacache_stream::constants::SKIP_DEPTH;
use crate::cmd::metacache_stream::metacache_stream_functions::{mcs_io_err, mcs_vre};
use crate::cmd::metacache_stream::s2_stream_reader::S2StreamReader;

// metacacheMsgpReader is the msgp.Reader (over an s2 reader) stand-in.
pub(crate) struct MetacacheMsgpReader {
    pub reader: S2StreamReader<Box<dyn Read + Send>>,
}

impl MetacacheMsgpReader {
pub(crate) fn read_byte(&mut self) -> Result<u8> {
        rmp::decode::read_int::<u8, _>(&mut self.reader).map_err(|error| match error {
            rmp::decode::NumValueReadError::InvalidMarkerRead(ioe) | rmp::decode::NumValueReadError::InvalidDataRead(ioe) => mcs_io_err(&ioe),
            other => anyhow!("{other:?}"),
        })
    }

// ReadBool returns (value, err) like msgp.
    pub(crate) fn read_bool(&mut self) -> (bool, Option<Error>) {
        match rmp::decode::read_bool(&mut self.reader) {
            Ok(value) => (value, None),
            Err(error) => (false, Some(mcs_vre(error))),
        }
    }

pub(crate) fn read_string(&mut self) -> Result<String> {
        let size = self.read_string_header()?;
        let mut temporary = Vec::new();
        self.r_read_full_capped(&mut temporary, size as usize)?;
        Ok(String::from_utf8_lossy(&temporary).to_string())
    }

// R_ReadFullCapped reads exactly `sz` bytes into `buf` (replacing its content) without trusting the declared size
    // for the allocation: a corrupt or hostile header ("a 4 GiB string") on a short stream fails with an unexpected EOF at
    // the end of the data instead of reserving the declared size up front.
    pub(crate) fn r_read_full_capped(&mut self, buffer: &mut Vec<u8>, size: usize) -> Result<()> {
        const STEP: usize = 1 << 20;
        buffer.clear();
        let mut left = size;
        while left > 0 {
            let step = left.min(STEP);
            let start = buffer.len();
            buffer.resize(start + step, 0);
            if let Err(error) = self.reader.read_exact(&mut buffer[start..]) {
                buffer.clear();
                return Err(mcs_io_err(&error));
            }
            left -= step;
        }
        Ok(())
    }

pub(crate) fn read_string_header(&mut self) -> Result<u32> {
        rmp::decode::read_str_len(&mut self.reader).map_err(mcs_vre)
    }

// ReadBytes reads a binary blob, appending to (reusing) the scratch buffer.
    pub(crate) fn read_bytes(&mut self, scratch: Vec<u8>) -> (Vec<u8>, Option<Error>) {
        let mut scratch = scratch;
        scratch.clear();
        let size = match rmp::decode::read_bin_len(&mut self.reader) {
            Ok(size) => size,
            Err(error) => return (scratch, Some(mcs_vre(error))),
        };
        if let Err(error) = self.r_read_full_capped(&mut scratch, size as usize) {
            return (scratch, Some(error));
        }
        (scratch, None)
    }

// Skip skips the next msgpack element of an entry: a name or a metadata blob. Nothing in a cache stream is nested, so
    // a container is refused instead of being followed (a hostile stream could nest it until the stack is gone).
    pub fn skip(&mut self) -> Result<()> {
        match rmpv::decode::read_value_with_max_depth(&mut self.reader, SKIP_DEPTH) {
            Ok(_) => Ok(()),
            Err(rmpv::decode::Error::InvalidMarkerRead(ioe)) | Err(rmpv::decode::Error::InvalidDataRead(ioe)) => Err(mcs_io_err(&ioe)),
            Err(error) => Err(anyhow!(error.to_string())),
        }
    }

// r.mr.R.Skip
    pub(crate) fn r_skip(&mut self, n: usize) -> Result<()> {
        let mut temporary = Vec::new();
        self.r_read_full_capped(&mut temporary, n)
    }
}
