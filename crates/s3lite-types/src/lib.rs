//! s3lite-types (rank R5): the vocabulary the object-store core shares with every layer above it. It holds data
//! shapes and pure helpers, no I/O and no global state: object / file / disk / bucket info, the xl.meta formats, the
//! endpoint and setup types, storage and object errors, the S3 API error codes and XML list shapes, and the
//! replication / lifecycle / IAM / erasure status vocabulary.
//!
//! The crate is filled in W3 of the workspace split (spec c5998d3e, relocation list R0..R14 of cce6fbc2): first the
//! items that lower stems need move into [`reloc`] (one module per relocation step, the old stems re-export them), then
//! the type stems themselves move in. Until the move is complete this crate only contains what has been relocated.
#![warn(unused_must_use)]
pub mod prelude;
pub mod domain;
pub mod reloc;
pub mod cmd;

// Layered seam (technique E1 of the split plan): the moved stems keep their `crate::vendor::..`, `crate::internal::..`,
// `crate::pkg::..`, `crate::admin_types`, `crate::s3_client` paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_admin_types as admin_types;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) mod internal {
    pub use s3lite_bucket_rules::internal::bucket;
    pub use s3lite_config::internal::config;
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_hash::internal::hash;
    pub use s3lite_http::internal::http;
    pub use s3lite_kernel::domain::kernel::bpool;
    pub use s3lite_kernel::internal::ioutil;
    pub use s3lite_logger::internal::logger;
    pub use s3lite_sysio::mountinfo;
}
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::{ellipses, net, set, wildcard};
}

#[cfg(test)]
mod codec_check_tests;
#[cfg(test)]
mod endpoint_tests;
#[cfg(test)]
mod ellipses_tests;
#[cfg(test)]
mod hostnet_tests;
#[cfg(test)]
mod endpoint_pool_tests;
#[cfg(test)]
mod codec_tests;
#[cfg(test)]
mod logic_tests;
#[cfg(test)]
mod object_error_tests;
#[cfg(test)]
mod object_info_tests;
#[cfg(test)]
mod file_info_tests;
#[cfg(test)]
mod domain_types_tests;
#[cfg(test)]
mod storage_error_tests;
#[cfg(test)]
mod latency_tests;
#[cfg(test)]
mod usage_tests;
#[cfg(test)]
mod vendor_idents_tests;
#[cfg(test)]
mod usage_cache_tests;
#[cfg(test)]
mod replication_vocab_tests;
#[cfg(test)]
mod reloc_vocab_tests;
#[cfg(test)]
mod bucket_vocab_tests;
#[cfg(test)]
mod erasure_vocab_tests;
#[cfg(test)]
mod bucket_stats_codec_tests;
#[cfg(test)]
mod datatype_tests;
#[cfg(test)]
mod replication_tests;
#[cfg(test)]
mod xl_meta_fixtures_tests;
#[cfg(test)]
mod xl_meta_header_tests;
#[cfg(test)]
mod xl_meta_version_tests;
#[cfg(test)]
mod xl_meta_v2_tests;
#[cfg(test)]
mod xl_meta_edit_tests;
#[cfg(test)]
mod xl_meta_buf_tests;
#[cfg(test)]
mod xl_meta_merge_tests;
#[cfg(test)]
mod xl_meta_inline_tests;
#[cfg(test)]
mod xl_meta_formats_tests;
#[cfg(test)]
mod xl_meta_misc_tests;
#[cfg(test)]
mod xl_meta_codec_tests;
#[cfg(test)]
mod xl_meta_damage_tests;

#[cfg(test)]
mod byte_pool_tests;

#[cfg(test)]
mod endpoint_ctx_tests;

#[cfg(test)]
mod golden_usage_cache_tests;

#[cfg(test)]
mod golden_xlmeta_tests;

#[cfg(test)]
mod meta_decrypter_tests;

#[cfg(test)]
mod meta_prefix_tests;

#[cfg(test)]
mod stored_versions_tests;

#[cfg(test)]
mod ops_usage_json_tests;

#[cfg(test)]
mod reloc_api_tests;

#[cfg(test)]
mod relocated_items_tests;

#[cfg(test)]
mod server_env_tests;

#[cfg(test)]
mod type_stems_tests;

#[cfg(test)]
mod xl_meta_settings_tests;
#[cfg(test)]
mod vendor_stored_tests;
