//! The metadata file of a bucket: how it is read and written, the migration of the configuration files of older releases,
//! the encryption of the remote targets, and the parsing of every configuration kind.

mod metadata_bucket;
mod files_load;

use metadata_bucket::{builtin_kms, has_not_found, store_legacy_files};
