//! PORT OF go-src/cmd/server-rlimit.go (96 lines)
//!
//! The limits of the process the server raises at start: the open file limit goes to its maximum, with a warning when even the
//! maximum is below what a production server needs. (The Go runtime knobs of the original, its maximum thread count, its
//! memory limit and the old-kernel warning, have no counterpart in this server.)
#![warn(unused_must_use)]
use s3lite_service_core::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

use s3lite_api::internal::logger;
use s3lite_api::pkg::sys;

/// The open file limit below which a production server is warned about.
const RECOMMENDED_OPEN_FILES: u64 = 4096;

/// The maximum of the open file limit of the process (unknown when the system does not tell).
pub(crate) struct OpenFileLimit {
    maximum: Option<u64>,
}

impl OpenFileLimit {
    pub(crate) fn read() -> OpenFileLimit {
        OpenFileLimit { maximum: sys::get_max_open_file_limit().ok().map(|(_, maximum)| maximum) }
    }

    /// The warning about a maximum that is too low for a production server.
    pub(crate) fn warning(&self) -> Option<String> {
        self.maximum.filter(|maximum| *maximum < RECOMMENDED_OPEN_FILES).map(|maximum| {
            format!("WARNING: maximum file descriptor limit {maximum} is too low for production servers. At least {RECOMMENDED_OPEN_FILES} is recommended. Fix with \"ulimit -n {RECOMMENDED_OPEN_FILES}\"")
        })
    }

    pub(crate) fn report(&self) {
        self.warning().iter().for_each(|warning| logger::info(warning, &[]));
    }

    /// Sets the limit of the process to its maximum.
    pub(crate) fn raise(&self) -> Result<()> {
        self.maximum.map_or(Ok(()), |maximum| sys::set_max_open_file_limit(maximum, maximum))
    }
}

pub(crate) fn set_max_resources() -> Result<()> {
    let limit = OpenFileLimit::read();
    limit.report();
    limit.raise()
}

#[cfg(test)]
mod tests;
