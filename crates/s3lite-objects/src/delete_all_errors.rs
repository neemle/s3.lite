use s3lite_types::cmd::{InsufficientWriteQuorum, NotImplemented};
use base64::Engine as _;
use s3lite_service_core::prelude::Error;

// errDeleteAllUnsupported: only a single-object delete of the pools
// purges all versions. Any other layer would turn the request into
// another delete.
pub fn err_delete_all_unsupported() -> Error {
    Error::new(NotImplemented { message: "purge of all versions is a single-object delete of the pools".to_string(), ..Default::default() })
}

// errDeleteAllHistoryUnavailable: a drive that may hold a revision of
// an approved version could not be read or decoded. Callers see a
// write quorum error.
pub fn err_delete_all_history_unavailable() -> Error {
    Error::new(InsufficientWriteQuorum { ..Default::default() }).context("a drive that may hold a version of the key cannot be read or decoded")
}
