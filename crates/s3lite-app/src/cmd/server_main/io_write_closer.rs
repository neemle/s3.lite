use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::ioutil as xioutil;
use std::io::Write as _;
use s3lite_api::internal::{config, handlers, logger};
use s3lite_api::pkg::{certs, env};
use std::sync::atomic::Ordering;
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;
use s3lite_api::internal::config::notify;
use s3lite_time::Timestamp;
use s3lite_api::s3_client::pkg::set;
use std::future::Future;

// Go: io.WriteCloser
pub trait IoWriteCloser: Send + Sync {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize>;
    fn close(&self) -> Result<()>;
}

impl IoWriteCloser for logger::Writer {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        logger::Writer::write_from(self, buffer)
    }
    fn close(&self) -> Result<()> {
        logger::Writer::close(self)
    }
}
