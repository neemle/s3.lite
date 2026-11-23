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
use crate::cmd::server_main::io_write_closer::IoWriteCloser;

// os.Stderr as an io.WriteCloser
pub(crate) struct OsStderr;

impl IoWriteCloser for OsStderr {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        std::io::stderr().write(buffer)
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
}
