//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.

use base64::Engine as _;
pub use s3lite_xl_storage::cmd::xl_storage_disk_id_check::*;
