//! PORT OF go-src/internal/hash/checksum.go (813 lines)

#![warn(unused_must_use)]

mod log_if_fn;
mod constants;
mod checksum_read;
mod checksum_header;
mod algorithm_checksum;
mod checksum_type;
mod checksum;
mod crc_kind;
mod crc_hasher;

pub(crate) use log_if_fn::LogIfFn;
pub use constants::{
    BASE_CHECKSUM_TYPES, CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME,
    CHECKSUM_FULL_OBJECT, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_INVALID, CHECKSUM_MULTIPART,
    CHECKSUM_NONE, CHECKSUM_SHA1, CHECKSUM_SHA256, CHECKSUM_TRAILING, SRV_MULTIPART_CHECKSUM,
    SRV_MULTIPART_CHECKSUM_TYPE,
};
pub(crate) use constants::{BASE_TYPE_MASK, BINARY_MAX_VARINT_LEN32};
pub use checksum_read::{
    binary_put_uvarint, binary_uvarint, checksum_string_to_type, new_checksum_from_data,
    new_checksum_header, new_checksum_type, read_check_sums, read_part_check_sums,
    set_log_if_hook,
};
pub(crate) use checksum_read::hash_log_if;
pub(crate) use checksum_header::new_checksum_with_type;
pub use checksum_header::{
    add_checksum_header, checksum_from_bytes, get_content_checksum,
    has_unsupported_checksum_header, is_supported_checksum_header, new_checksum_string,
    transfer_checksum_header,
};
pub(crate) use algorithm_checksum::read_content_checksum;
pub use checksum_type::ChecksumType;
pub use checksum::Checksum;
pub(crate) use crc_kind::CrcKind;
pub(crate) use crc_hasher::CrcHasher;

use constants::{LOG_IF_HOOK};
use checksum_read::{h_get};
use algorithm_checksum::{crc64_update};
