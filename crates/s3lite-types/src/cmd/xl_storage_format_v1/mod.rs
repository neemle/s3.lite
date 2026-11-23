//! PORT OF go-src/cmd/xl-storage-format-v1.go (279 lines)

#![warn(unused_must_use)]

mod constants;
mod xl_meta_v1_object;
mod xl_meta;
mod xl_meta_v1_object_srv;
mod stat_info;
mod erasure_info;
mod object_part_info;
mod checksum_info;
mod checksum_info_json;

pub use constants::{LEGACY_DATA_DIR, XL_STORAGE_FORMAT_FILE_V1};
pub(crate) use constants::{XL_META_FORMAT, XL_META_VERSION100, XL_META_VERSION101};
pub use xl_meta_v1_object::XlMetaV1Object;
pub(crate) use xl_meta::{is_xl_meta_erasure_info_valid, is_xl_meta_format_valid};
pub use xl_meta_v1_object_srv::XlMetaV1ObjectSrv;
pub use stat_info::StatInfo;
pub use erasure_info::ErasureInfo;
pub use object_part_info::ObjectPartInfo;
pub use checksum_info::ChecksumInfo;
pub(crate) use checksum_info_json::ChecksumInfoJSON;
pub use crate::reloc::erasure::BitrotAlgorithm;
pub use crate::reloc::erasure::DEFAULT_BITROT_ALGORITHM;
pub use crate::reloc::erasure::BLAKE2B512;
pub use crate::reloc::erasure::HIGHWAY_HASH256;
pub use crate::reloc::erasure::HIGHWAY_HASH256_S;
pub use crate::reloc::erasure::SHA256;
