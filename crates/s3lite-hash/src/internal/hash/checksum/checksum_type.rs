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
use crate::internal::hash::checksum::constants::{BASE_TYPE_MASK, CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_INVALID, CHECKSUM_MULTIPART, CHECKSUM_NONE, CHECKSUM_SHA1, CHECKSUM_SHA256, CHECKSUM_TRAILING};
use crate::internal::hash::checksum::crc_kind::CrcKind;
use crate::internal::hash::checksum::crc_hasher::CrcHasher;

// ChecksumType contains information about the checksum type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ChecksumType(pub u32);

impl std::ops::BitOr for ChecksumType {
    type Output = ChecksumType;
    fn bitor(self, rhs: ChecksumType) -> ChecksumType {
        ChecksumType(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for ChecksumType {
    type Output = ChecksumType;
    fn bitand(self, rhs: ChecksumType) -> ChecksumType {
        ChecksumType(self.0 & rhs.0)
    }
}

impl std::ops::BitOrAssign for ChecksumType {
    fn bitor_assign(&mut self, rhs: ChecksumType) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitXorAssign for ChecksumType {
    fn bitxor_assign(&mut self, rhs: ChecksumType) {
        self.0 ^= rhs.0;
    }
}

impl ChecksumType {
// Is returns if c is all of t.
    pub fn is(&self, checksum_type: ChecksumType) -> bool {
        if checksum_type == CHECKSUM_NONE {
            return *self == CHECKSUM_NONE;
        }
        *self & checksum_type == checksum_type
    }

// Base returns the base checksum (if any)
    pub fn base(&self) -> ChecksumType {
        *self & BASE_TYPE_MASK
    }

// Key returns the header key.
    // returns empty string if invalid or none.
    pub fn key(&self) -> String {
        let kind = *self;
        if kind.is(CHECKSUM_CRC32) {
            return xhttp::AMZ_CHECKSUM_CRC32.to_string();
        } else if kind.is(CHECKSUM_CRC32_C) {
            return xhttp::AMZ_CHECKSUM_CRC32_C.to_string();
        } else if kind.is(CHECKSUM_SHA1) {
            return xhttp::AMZ_CHECKSUM_SHA1.to_string();
        } else if kind.is(CHECKSUM_SHA256) {
            return xhttp::AMZ_CHECKSUM_SHA256.to_string();
        } else if kind.is(CHECKSUM_CRC64_NVME) {
            return xhttp::AMZ_CHECKSUM_CRC64_NVME.to_string();
        }
        String::new()
    }

// RawByteLen returns the size of the un-encoded checksum.
    pub fn raw_byte_len(&self) -> usize {
        let kind = *self;
        if kind.is(CHECKSUM_CRC32) {
            return 4;
        } else if kind.is(CHECKSUM_CRC32_C) {
            return 4;
        } else if kind.is(CHECKSUM_SHA1) {
            return 20; // sha1.Size
        } else if kind.is(CHECKSUM_SHA256) {
            return sha256::SIZE;
        } else if kind.is(CHECKSUM_CRC64_NVME) {
            return 8; // crc64.Size
        }
        0
    }

// IsSet returns whether the type is valid and known.
    pub fn is_set(&self) -> bool {
        !self.is(CHECKSUM_INVALID) && !self.base().is(CHECKSUM_NONE)
    }

// String returns the type as a string.
    pub fn string(&self) -> String {
        let kind = *self;
        if kind.is(CHECKSUM_CRC32) {
            return "CRC32".to_string();
        } else if kind.is(CHECKSUM_CRC32_C) {
            return "CRC32C".to_string();
        } else if kind.is(CHECKSUM_SHA1) {
            return "SHA1".to_string();
        } else if kind.is(CHECKSUM_SHA256) {
            return "SHA256".to_string();
        } else if kind.is(CHECKSUM_CRC64_NVME) {
            return "CRC64NVME".to_string();
        } else if kind.is(CHECKSUM_NONE) {
            return String::new();
        }
        "invalid".to_string()
    }

// StringFull returns the type and all flags as a string.
    pub fn string_full(&self) -> String {
        let kind = *self;
        let mut out = vec![kind.string()];
        if kind.is(CHECKSUM_MULTIPART) {
            out.push("MULTIPART".to_string());
        }
        if kind.is(CHECKSUM_INCLUDES_MULTIPART) {
            out.push("INCLUDESMP".to_string());
        }
        if kind.is(CHECKSUM_TRAILING) {
            out.push("TRAILING".to_string());
        }
        if kind.is(CHECKSUM_FULL_OBJECT) {
            out.push("FULLOBJ".to_string());
        }
        out.join("|")
    }

// FullObjectRequested will return if the checksum type indicates full object checksum was requested.
    pub fn full_object_requested(&self) -> bool {
        *self & CHECKSUM_FULL_OBJECT == CHECKSUM_FULL_OBJECT || self.is(CHECKSUM_CRC64_NVME)
    }

// IsMultipartComposite returns true if the checksum is multipart and full object was not requested.
    pub fn is_multipart_composite(&self) -> bool {
        self.is(CHECKSUM_MULTIPART) && !self.full_object_requested()
    }

// ObjType returns a string to return as x-amz-checksum-type.
    pub fn obj_type(&self) -> String {
        if self.is_multipart_composite() {
            return xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE.to_string();
        }
        xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT.to_string()
    }

// CanMerge will return if the checksum type indicates that checksums can be merged.
    pub fn can_merge(&self) -> bool {
        self.is(CHECKSUM_CRC64_NVME) || self.is(CHECKSUM_CRC32_C) || self.is(CHECKSUM_CRC32)
    }

// Hasher returns a hasher corresponding to the checksum type.
    // Returns nil if no checksum.
    pub fn hasher(&self) -> Option<Box<dyn DynDigest + Send>> {
        let kind = *self;
        if kind.is(CHECKSUM_CRC32) {
            return Some(Box::new(CrcHasher::new(CrcKind::Ieee)));
        } else if kind.is(CHECKSUM_CRC32_C) {
            return Some(Box::new(CrcHasher::new(CrcKind::Castagnoli)));
        } else if kind.is(CHECKSUM_SHA1) {
            use sha1::Digest;
            return Some(Box::new(<sha1::Sha1 as Digest>::new()));
        } else if kind.is(CHECKSUM_SHA256) {
            return Some(Box::new(sha256::new()));
        } else if kind.is(CHECKSUM_CRC64_NVME) {
            return Some(Box::new(CrcHasher::new(CrcKind::Nvme)));
        }
        None
    }

// Trailing return whether the checksum is trailing.
    pub fn trailing(&self) -> bool {
        self.is(CHECKSUM_TRAILING)
    }
}
