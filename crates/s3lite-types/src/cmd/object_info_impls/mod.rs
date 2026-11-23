//! Inherent impl blocks of `FileInfo`/`ErasureInfo`/`ObjectInfo`/`ReplicateObjectInfo`/`MultipartInfo` that lived in other stems of
//! `cmd` (erasure_metadata, erasure_healing, bucket_lifecycle, bucket_replication_utils, object_api_utils, encryption_v1): an inherent
//! impl must sit in the crate of its type (W3 phase 2). The stems they came from keep only what needs services or globals.

#![warn(unused_must_use)]

mod object_info_impls;
mod replicate_object_info_impls;
mod target_replication;
mod multipart_info_impls;

use target_replication::{log_checksum_decrypt_error, target_replication_status_of};
