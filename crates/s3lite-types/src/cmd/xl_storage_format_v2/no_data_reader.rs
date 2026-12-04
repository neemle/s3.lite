use s3lite_msgp as msgp;
use anyhow::anyhow;
use crate::prelude::Result;
use crate::cmd::storage_errors::StorageError;

/// The state of readXLMetaNoData: what has been read of the xl.meta so far, and what may still be read.
pub(super) struct NoDataReader<'r> {
    pub(super) buf: Vec<u8>,
    pub(super) source: &'r mut dyn std::io::Read,
    pub(super) has_full: bool,
    pub(super) size: i64,
}

impl NoDataReader<'_> {
/// Makes sure at least n bytes are buffered.
    pub(super) fn read_more(&mut self, n: i64) -> Result<()> {
        let has = self.buf.len() as i64;
        if has >= n {
            return Ok(());
        }
        if self.has_full || n > self.size {
            return Err(anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)));
        }
        self.buf.resize(n as usize, 0);
        if let Err(mut err) = self.source.read_exact(&mut self.buf[has as usize..]) {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                // Returned if we read nothing.
                err = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
            }
            let text = format!("readXLMetaNoData(readMore): {err}");
            return Err(anyhow::Error::new(err).context(text));
        }
        Ok(())
    }

/// Reads the metadata (and its CRC from v1.2 on) and truncates the buffer right behind it, dropping the data.
    pub(super) fn truncate_after_meta(&mut self, tmp_off: usize, minor: u16) -> Result<()> {
        let (sz, tmp2) = msgp::read_bytes_header(&self.buf[tmp_off..])
            .map_err(|error| anyhow!("readXLMetaNoData(read_meta): unknown metadata version {}", error))?;
        let mut want = sz as i64 + (self.buf.len() - tmp2.len()) as i64;

        // v1.1 does not have CRC.
        if minor < 2 {
            self.read_more(want)?;
            self.buf.truncate(want as usize);
            return Ok(());
        }

        // CRC is variable length, so we need to truncate exactly that.
        let want_max = std::cmp::min(want + msgp::UINT32_SIZE as i64, self.size);
        self.read_more(want_max)?;

        if (self.buf.len() as i64) < want {
            let (len, error) = (self.buf.len(), StorageError::FileCorrupt);
            return Err(anyhow!("buffer shorter than expected (buflen: {}, want: {}): {}", len, want, error));
        }

        let temporary = &self.buf[want as usize..];
        let (_, after) = msgp::read_uint32_bytes(temporary)
            .map_err(|error| anyhow!("readXLMetaNoData(read_meta): unknown metadata version {}", error))?;
        want += (temporary.len() - after.len()) as i64;

        self.buf.truncate(want as usize);
        Ok(())
    }
}
