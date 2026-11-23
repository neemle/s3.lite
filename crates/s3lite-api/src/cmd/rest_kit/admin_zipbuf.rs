//! A zip archive built in memory, for the admin replies that are a zip of small documents (IAM export): the reply is
//! only sent when the whole archive was written, so a failing entry gives an error reply and not a broken zip.
use anyhow::anyhow;
use s3lite_erasure::cmd::ReadAt;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::ZipOut;
use s3lite_types::cmd::EndpointsListExt;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use axum::body::Body;
use axum::response::Response;
use s3lite_time::Timestamp;
use std::sync::{Arc, Mutex, PoisonError};

/// The sink under the zip writer: bytes into a buffer that the [`ZipBuf`] reads back.
pub(crate) struct SharedSink(pub(crate) Arc<Mutex<Vec<u8>>>);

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
        self.zip.close().expect("closing an archive over an in-memory sink cannot fail");
        Ok(std::mem::take(&mut *self.buf.lock().unwrap_or_else(PoisonError::into_inner)))
    }

    /// The reply of the finished archive: 200 with the zip as body.
    pub(crate) fn into_reply(self) -> anyhow::Result<Response> {
        self.finish().map(|archive| {
            let mut resp = Response::new(Body::from(archive));
            super::reply::set_header(&mut resp, "content-type", "application/zip");
            resp
        })
    }
}
