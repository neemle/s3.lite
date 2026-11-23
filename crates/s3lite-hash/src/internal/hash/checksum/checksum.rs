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
use crate::internal::hash::checksum::constants::{BINARY_MAX_VARINT_LEN32, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_INVALID, CHECKSUM_MULTIPART, CHECKSUM_NONE, CHECKSUM_TRAILING};
use crate::internal::hash::checksum::checksum_read::{binary_put_uvarint, hash_log_if};
use crate::internal::hash::checksum::checksum_type::ChecksumType;

// Checksum is a type and base 64 encoded value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checksum {
    pub type_: ChecksumType,
    pub encoded: String,
    pub raw: Vec<u8>,
    pub want_parts: i64,
}

impl Checksum {
// AppendTo will append the checksum to b.
    // 'parts' is used when checksum has ChecksumMultipart set.
    // ReadCheckSums reads the values back.
    // TODO(port): Go allows a nil *Checksum receiver (returns nil); callers holding Option<Checksum> must handle None themselves.
    pub fn append_to(&mut self, bytes: Vec<u8>, parts: Option<&[u8]>) -> Vec<u8> {
        let mut bytes = bytes;
        let parts: &[u8] = parts.unwrap_or(&[]);
        let mut temporary = [0u8; BINARY_MAX_VARINT_LEN32];
        let n = binary_put_uvarint(&mut temporary, self.type_.0 as u64);
        let crc = self.raw.clone();
        if self.type_.trailing() {
            // When we serialize we don't care if it was trailing.
            self.type_ ^= CHECKSUM_TRAILING;
        }
        if crc.len() != self.type_.raw_byte_len() {
            return bytes;
        }
        bytes.extend_from_slice(&temporary[..n]);
        bytes.extend_from_slice(&crc);
        if self.type_.is(CHECKSUM_MULTIPART) {
            let (checksums, parts) = self.multipart_count(parts);
            let n = binary_put_uvarint(&mut temporary, checksums as u64);
            bytes.extend_from_slice(&temporary[..n]);
            if parts.len() > 0 {
                bytes.extend_from_slice(parts);
            }
        }
        bytes
    }

// multipartCount returns the part count to serialize for a multipart checksum together
    // with the per-part checksums to append (empty unless the type includes them).
    fn multipart_count<'a>(&self, parts: &'a [u8]) -> (i64, &'a [u8]) {
        let mut parts = parts;
        let mut checksums: i64 = 0;
        if self.want_parts > 0 && !self.type_.is(CHECKSUM_INCLUDES_MULTIPART) {
            checksums = self.want_parts;
        }
        // Ensure we don't divide by 0:
        if self.type_.raw_byte_len() == 0 || !parts.len().is_multiple_of(self.type_.raw_byte_len()) {
            hash_log_if(CancellationToken::new(), anyhow!("internal error: Unexpected checksum length: {}, each checksum {}", parts.len(), self.type_.raw_byte_len()));
            checksums = 0;
            parts = &[];
        } else if parts.len() > 0 {
            checksums = (parts.len() / self.type_.raw_byte_len()) as i64;
        }
        if !self.type_.is(CHECKSUM_INCLUDES_MULTIPART) {
            parts = &[];
        }
        (checksums, parts)
    }

// Valid returns whether checksum is valid.
    pub fn valid(&self) -> bool {
        if self.type_ == CHECKSUM_INVALID {
            return false;
        }
        if self.encoded.len() == 0 || self.type_.trailing() {
            return self.type_.is(CHECKSUM_NONE) || self.type_.trailing();
        }
        self.type_.raw_byte_len() == self.raw.len()
    }

// Matches returns whether given content matches c.
    pub fn matches(&self, content: &[u8], parts: i64) -> Result<()> {
        if self.encoded.len() == 0 {
            return Ok(());
        }
        let mut hasher = self.type_.hasher().expect("nil hasher");
        hasher.update(content);
        let sum = hasher.box_clone().finalize().to_vec();
        if self.want_parts > 0 && self.want_parts != parts {
            return Err(Error::from(ChecksumMismatch {
                algorithm: self.type_.string(),
                want: format!("{}-{}", self.encoded, self.want_parts),
                got: format!("{}-{}", base64::engine::general_purpose::STANDARD.encode(&sum), parts),
            }));
        }

        if sum != self.raw {
            return Err(Error::from(ChecksumMismatch {
                algorithm: self.type_.string(),
                want: self.encoded.clone(),
                got: base64::engine::general_purpose::STANDARD.encode(&sum),
            }));
        }
        Ok(())
    }

// AsMap returns the checksum as a map[string]string.
    pub fn as_map(&self) -> Option<HashMap<String, String>> {
        if !self.valid() {
            return None;
        }
        Some(HashMap::from([
            (self.type_.string(), self.encoded.clone()),
            (xhttp::AMZ_CHECKSUM_TYPE.to_string(), self.type_.obj_type()),
        ]))
    }
}
