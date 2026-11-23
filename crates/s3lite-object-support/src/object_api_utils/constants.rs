use crate::*;
use s3lite_service_core::internal::http as xhttp;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_s2 as s2;
use s3lite_types::reloc::misc::{
    MPART_META_PREFIX, ROLLBACK_ID_KEY, clean_metadata, clean_metadata_keys, extract_e_tag,
    must_get_uuid, must_get_uuid_bytes, remove_standard_storage_class,
};
use s3lite_kernel::domain::kernel::objnames::{
    SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR, has_suffix, is_valid_object_name,
    is_valid_object_prefix, retain_slash,
};
use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};
use s3lite_crypto::internal::crypto::Type;
use s3lite_service_core::cmd::{
    STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES, STANDARD_EXCLUDE_COMPRESS_EXTENSIONS,
    metadata_encrypter, sync_read_from,
};
use s3lite_config::internal::config::compress;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use s3lite_kernel::domain::kernel::{net, wildcard};
use anyhow::{Context, Result, anyhow};
use s3lite_types::reloc::readers::{
    GetObjectReader, PutObjReader, SealMD5CurrFn, new_put_obj_reader, seal_e_tag, seal_e_tag_fn,
};
use std::sync::LazyLock;
use rand::{RngExt, SeedableRng};
use s3lite_rt::io;
#[cfg(not(target_arch = "x86_64"))]
use crate::object_api_utils::compress_options::platform_compress_options;

// Pad Encrypted+Compressed files to a multiple of this.
pub(crate) const COMP_PAD_ENCRYPTED: usize = 256;

// Disable compressed file indices below this size
pub const COMP_MIN_INDEX_SIZE: i64 = 8 << 20;

// compressOpts are the options for writing compressed data.
// func init(): on amd64 we have assembly and can use stronger compression.
pub static COMPRESS_OPTS: LazyLock<Vec<s2::WriterOption>> = LazyLock::new(platform_compress_options);

// compressSelfTest performs a self-test to ensure that compression
// algorithms completes a roundtrip. If any algorithm
// produces an incorrect checksum it fails with a hard error.
//
// compressSelfTest tries to catch any issue in the compression implementation
// early instead of silently corrupting data.
pub(super) const SELF_TEST_ERROR: &str = "compress: error on self-test";
