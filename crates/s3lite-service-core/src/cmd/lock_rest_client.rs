//! Facade over s3lite-rpc-client plus `newLockAPI`, which needs the process-wide local locker (`globalLockServer`,
//! `newLocker`) and therefore stays in the root crate.
#![warn(unused_must_use)]

use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
pub use s3lite_rpc_client::cmd::lock_rest_client::*;
