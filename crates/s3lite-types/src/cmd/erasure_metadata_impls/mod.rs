//! Inherent impl blocks of `FileInfo`/`ErasureInfo`/`ObjectInfo`/`ReplicateObjectInfo`/`MultipartInfo` that lived in other stems of
//! `cmd` (erasure_metadata, erasure_healing, bucket_lifecycle, bucket_replication_utils, object_api_utils, encryption_v1): an inherent
//! impl must sit in the crate of its type (W3 phase 2). The stems they came from keep only what needs services or globals.

#![warn(unused_must_use)]

mod file_info_impls;
mod file_info_impls_2;
mod erasure_info_impls;
mod tier_refuses;
mod file_info_impls_base_object_info;

pub use tier_refuses::tier_refuses_delete_all;
