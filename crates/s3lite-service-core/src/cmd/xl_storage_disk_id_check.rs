//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.

use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
pub use s3lite_xl_storage::cmd::xl_storage_disk_id_check::*;
