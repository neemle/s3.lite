//! Reading back what a target stored in its queue directory.
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

/// A missing item is `None`, not an error: the replay may offer a key whose entry was already sent and removed.
pub(crate) fn existing_only<T>(read: Result<T>) -> Result<Option<T>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.downcast_ref::<std::io::Error>().is_some_and(|io_error| io_error.kind() == std::io::ErrorKind::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}
