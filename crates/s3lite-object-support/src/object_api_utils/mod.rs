//! PORT OF go-src/cmd/object-api-utils.go (1369 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;
#[cfg(test)]
mod compressed_offsets_tests;

mod constants;
mod compress_options;
mod sync_get_object_reader;
mod s2_compressed;
mod s2_read_closer;

pub(crate) use constants::COMP_PAD_ENCRYPTED;
pub use constants::{COMPRESS_OPTS, COMP_MIN_INDEX_SIZE};
pub use compress_options::{
    compress_self_test, compression_index_encrypter, get_hosts_slice, is_compressible,
    new_s2_compress_reader, new_s2_compress_stream,
};
pub(crate) use compress_options::{check_roundtrip, exclude_for_compression, has_pattern, has_string_suffix_in_slice};
pub use sync_get_object_reader::SyncGetObjectReader;
pub use s2_compressed::S2Compressed;
pub use s3lite_types::reloc::misc::MPART_META_PREFIX;
pub use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
pub use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR_CHAR;
pub use s3lite_kernel::domain::kernel::objnames::has_suffix;
pub use s3lite_kernel::domain::kernel::objnames::is_valid_object_name;
pub use s3lite_kernel::domain::kernel::objnames::is_valid_object_prefix;
pub use s3lite_kernel::domain::kernel::objnames::retain_slash;
pub use s3lite_kernel::domain::kernel::pathjoin::has_suffix_byte;
pub use s3lite_kernel::domain::kernel::pathjoin::path_join;
pub use s3lite_types::reloc::misc::clean_metadata;
pub use s3lite_types::reloc::misc::remove_standard_storage_class;
pub use s3lite_types::reloc::misc::ROLLBACK_ID_KEY;
pub use s3lite_types::reloc::misc::must_get_uuid;
pub use s3lite_types::reloc::misc::must_get_uuid_bytes;
pub use s3lite_types::reloc::misc::clean_metadata_keys;
pub use s3lite_types::reloc::misc::extract_e_tag;
pub use s3lite_types::reloc::readers::GetObjectReader;
pub use s3lite_types::reloc::readers::new_put_obj_reader;
pub use s3lite_types::reloc::readers::PutObjReader;
pub use s3lite_types::reloc::readers::SealMD5CurrFn;
pub use s3lite_types::reloc::readers::seal_e_tag;
pub use s3lite_types::reloc::readers::seal_e_tag_fn;

use constants::{SELF_TEST_ERROR};
#[cfg(target_arch = "x86_64")]
use compress_options::{platform_compress_options};
#[cfg(not(target_arch = "x86_64"))]
use compress_options::{platform_compress_options};
use s2_read_closer::{S2ReadCloser};
