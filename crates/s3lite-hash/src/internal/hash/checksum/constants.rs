use base64::Engine as _;
use crate::internal::headers as xhttp;
use crate::prelude::{Error, Result};
use sha2::digest::{DynDigest, InvalidBufferSize};
use tokio_util::sync::CancellationToken;
use crate::internal::hash::sha256;
use crate::internal::hash::errors::ChecksumMismatch;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::hash::crc::CRC64_TABLE;
use crate::internal::hash::reader::ERR_INVALID_CHECKSUM;
use crate::internal::hash::checksum::log_if_fn::LogIfFn;
use crate::internal::hash::checksum::checksum_type::ChecksumType;

pub(super) static LOG_IF_HOOK: std::sync::OnceLock<LogIfFn> = std::sync::OnceLock::new();

// SrvMultipartChecksum is as metadata on multipart uploads to indicate checksum type.
pub const SRV_MULTIPART_CHECKSUM: &str = "x-minio-multipart-checksum";

// SrvMultipartChecksumType is as metadata on multipart uploads to indicate checksum type.
pub const SRV_MULTIPART_CHECKSUM_TYPE: &str = "x-minio-multipart-checksum-type";

// ChecksumTrailing indicates the checksum will be sent in the trailing header.
// Another checksum type will be set.
pub const CHECKSUM_TRAILING: ChecksumType = ChecksumType(1 << 0);

// ChecksumSHA256 indicates a SHA256 checksum.
pub const CHECKSUM_SHA256: ChecksumType = ChecksumType(1 << 1);

// ChecksumSHA1 indicates a SHA-1 checksum.
pub const CHECKSUM_SHA1: ChecksumType = ChecksumType(1 << 2);

// ChecksumCRC32 indicates a CRC32 checksum with IEEE table.
pub const CHECKSUM_CRC32: ChecksumType = ChecksumType(1 << 3);

// ChecksumCRC32C indicates a CRC32 checksum with Castagnoli table.
pub const CHECKSUM_CRC32_C: ChecksumType = ChecksumType(1 << 4);

// ChecksumInvalid indicates an invalid checksum.
pub const CHECKSUM_INVALID: ChecksumType = ChecksumType(1 << 5);

// ChecksumMultipart indicates the checksum is from a multipart upload.
pub const CHECKSUM_MULTIPART: ChecksumType = ChecksumType(1 << 6);

// ChecksumIncludesMultipart indicates the checksum also contains part checksums.
pub const CHECKSUM_INCLUDES_MULTIPART: ChecksumType = ChecksumType(1 << 7);

// ChecksumCRC64NVME indicates CRC64 with 0xad93d23594c93659 polynomial.
pub const CHECKSUM_CRC64_NVME: ChecksumType = ChecksumType(1 << 8);

// ChecksumFullObject indicates the checksum is of the full object,
// not checksum of checksums. Should only be set on ChecksumMultipart
pub const CHECKSUM_FULL_OBJECT: ChecksumType = ChecksumType(1 << 9);

// ChecksumNone indicates no checksum.
pub const CHECKSUM_NONE: ChecksumType = ChecksumType(0);

pub(crate) const BASE_TYPE_MASK: ChecksumType = ChecksumType(CHECKSUM_SHA256.0 | CHECKSUM_SHA1.0 | CHECKSUM_CRC32.0 | CHECKSUM_CRC32_C.0 | CHECKSUM_CRC64_NVME.0);

// BaseChecksumTypes is a list of all the base checksum types.
pub const BASE_CHECKSUM_TYPES: [ChecksumType; 5] = [CHECKSUM_SHA256, CHECKSUM_SHA1, CHECKSUM_CRC32, CHECKSUM_CRC64_NVME, CHECKSUM_CRC32_C];

// binary.MaxVarintLen32
pub(crate) const BINARY_MAX_VARINT_LEN32: usize = 5;
