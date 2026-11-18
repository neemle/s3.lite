//! A zip archive built in memory, for the admin replies that are a zip of small documents (IAM export): the reply is
//! only sent when the whole archive was written, so a failing entry gives an error reply and not a broken zip.
use super::super::*;
use axum::body::Body;
use axum::response::Response;
use s3lite_time::Timestamp;
use std::sync::{Arc, Mutex, PoisonError};

/// The sink under the zip writer: bytes into a buffer that the [`ZipBuf`] reads back.
struct SharedSink(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for SharedSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A zip archive under construction.
pub struct ZipBuf {
    zip: ZipOut,
    buf: Arc<Mutex<Vec<u8>>>,
}

impl Default for ZipBuf {
    fn default() -> Self {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        ZipBuf { zip: ZipOut::new(Box::new(SharedSink(buffer.clone()))), buf: buffer }
    }
}

impl ZipBuf {
    pub fn new() -> ZipBuf {
        ZipBuf::default()
    }

    /// Adds a file entry with the given unix mode.
    pub fn add(&mut self, name: &str, mode: u32, mtime: Timestamp, data: &[u8]) -> anyhow::Result<()> {
        self.zip.add(name, mode, mtime, &mut std::io::Cursor::new(data))
    }

    /// Closes the archive and returns its bytes.
    pub fn finish(mut self) -> anyhow::Result<Vec<u8>> {
        self.zip.close()?;
        Ok(std::mem::take(&mut *self.buf.lock().unwrap_or_else(PoisonError::into_inner)))
    }

    /// The reply of the finished archive: 200 with the zip as body.
    pub(crate) fn into_reply(self) -> anyhow::Result<Response> {
        let mut resp = Response::new(Body::from(self.finish()?));
        super::reply::set_header(&mut resp, "content-type", "application/zip");
        Ok(resp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_reads_back() {
        let mut zip = ZipBuf::new();
        zip.add("dir/a.json", 0o600, Timestamp::now(), b"{\"a\":1}").unwrap();
        zip.add("b.json", 0o600, Timestamp::now(), b"[]").unwrap();
        let mut zin = ZipIn::new(zip.finish().unwrap()).unwrap();
        let mut got = String::new();
        std::io::Read::read_to_string(&mut zin.open("dir/a.json").unwrap(), &mut got).unwrap();
        assert_eq!(got, "{\"a\":1}");
        assert_eq!(zin.size("b.json"), 2);
    }
}
