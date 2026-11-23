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
use crate::internal::hash::checksum::constants::{CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_INVALID, CHECKSUM_MULTIPART, CHECKSUM_NONE, CHECKSUM_SHA1, CHECKSUM_SHA256, LOG_IF_HOOK};
use crate::internal::hash::checksum::checksum_type::ChecksumType;
use crate::internal::hash::checksum::checksum::Checksum;

/// Installs the sink for internal errors; only the first call wins and reports `true`.
pub fn set_log_if_hook(f: LogIfFn) -> bool {
    LOG_IF_HOOK.set(f).is_ok()
}

pub(crate) fn hash_log_if(_ctx: CancellationToken, err: Error) {
    match LOG_IF_HOOK.get() {
        Some(hook) => hook(err),
        None => eprintln!("hash: {err:#}"),
    }
}

// ChecksumStringToType is like NewChecksumType but without the `mode`
pub fn checksum_string_to_type(alg: &str) -> ChecksumType {
    match alg.to_uppercase().as_str() {
        "CRC32" => CHECKSUM_CRC32,
        "CRC32C" => CHECKSUM_CRC32_C,
        "SHA1" => CHECKSUM_SHA1,
        "SHA256" => CHECKSUM_SHA256,
        "CRC64NVME" => CHECKSUM_CRC64_NVME,
        "" => CHECKSUM_NONE,
        _ => CHECKSUM_INVALID,
    }
}

// NewChecksumType returns a checksum type based on the algorithm string and obj type.
pub fn new_checksum_type(alg: &str, obj_type: &str) -> ChecksumType {
    let full = if obj_type == xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT {
        CHECKSUM_FULL_OBJECT
    } else if obj_type == xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE || obj_type == "" {
        ChecksumType(0)
    } else {
        return CHECKSUM_INVALID;
    };
    let composite = full == ChecksumType(0);

    match alg.to_uppercase().as_str() {
        "CRC32" => CHECKSUM_CRC32 | full,
        "CRC32C" => CHECKSUM_CRC32_C | full,
        "SHA1" if composite => CHECKSUM_SHA1,
        "SHA256" if composite => CHECKSUM_SHA256,
        "CRC64NVME" if obj_type != xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE => CHECKSUM_CRC64_NVME,
        "" if composite => CHECKSUM_NONE,
        _ => CHECKSUM_INVALID,
    }
}

// h.Get(k): the first value of the header, "" when it is absent (or not visible ASCII).
pub(super) fn h_get(headers: &http::HeaderMap, key: &str) -> String {
    headers.get(key).and_then(|value| value.to_str().ok()).unwrap_or("").to_string()
}

// NewChecksumHeader returns a checksum type based on the algorithm string.
pub fn new_checksum_header(headers: &http::HeaderMap) -> ChecksumType {
    new_checksum_type(&h_get(headers, xhttp::AMZ_CHECKSUM_ALGO), &h_get(headers, xhttp::AMZ_CHECKSUM_TYPE))
}

// binary.Uvarint
pub fn binary_uvarint(buffer: &[u8]) -> (u64, i64) {
    let mut x: u64 = 0;
    let mut sum: u32 = 0;
    for (i, &byte) in buffer.iter().enumerate() {
        if i == 10 {
            // MaxVarintLen64
            return (0, -((i + 1) as i64)); // overflow
        }
        if byte < 0x80 {
            if i == 9 && byte > 1 {
                return (0, -((i + 1) as i64)); // overflow
            }
            return (x | (byte as u64) << sum, (i + 1) as i64);
        }
        x |= ((byte & 0x7f) as u64) << sum;
        sum += 7;
    }
    (0, 0)
}

// binary.PutUvarint
pub fn binary_put_uvarint(buffer: &mut [u8], x: u64) -> usize {
    let mut x = x;
    let mut i = 0;
    while x >= 0x80 {
        buffer[i] = (x as u8) | 0x80;
        x >>= 7;
        i += 1;
    }
    buffer[i] = x as u8;
    i + 1
}

// NewChecksumFromData returns a new Checksum, using specified algorithm type on data.
pub fn new_checksum_from_data(checksum_type: ChecksumType, data: &[u8]) -> Option<Checksum> {
    if !checksum_type.is_set() {
        return None;
    }
    let mut hasher = checksum_type.hasher().unwrap();
    hasher.update(data);
    let raw = hasher.box_clone().finalize().to_vec();
    Some(Checksum { type_: checksum_type, encoded: base64::engine::general_purpose::STANDARD.encode(&raw), raw, want_parts: 0 })
}

// readMultipartTail parses what follows the main checksum of a multipart checksum: the part count and
// the optional per-part checksums. It returns the checksum string to report and the remaining input,
// or None when the input is corrupt.
fn read_multipart_tail(typ: ChecksumType, bytes: &[u8], length: usize, part: i64, cs: String) -> Option<(String, &[u8])> {
    let (kind, n) = binary_uvarint(bytes);
    if n < 0 {
        return None;
    }
    let mut cs = cs;
    if !typ.full_object_requested() {
        cs = format!("{}-{}", cs, kind);
    }
    let mut bytes = &bytes[n as usize..];
    if part > 0 {
        cs = String::new();
    }
    if typ.is(CHECKSUM_INCLUDES_MULTIPART) {
        // A corrupt count must not overflow the multiplication.
        let want_len = match (kind as usize).checked_mul(length) {
            Some(n) if n <= bytes.len() => n,
            _ => return None,
        };
        // Read part checksum
        if part > 0 && (part as u64) <= kind {
            let offset = (part as usize - 1) * length;
            let part_cs = &bytes[offset..];
            cs = base64::engine::general_purpose::STANDARD.encode(&part_cs[..length]);
        }
        bytes = &bytes[want_len..];
    }
    Some((cs, bytes))
}

// insertChecksum records a non-empty checksum and its object type in res.
fn insert_checksum(res: &mut HashMap<String, String>, typ: ChecksumType, cs: String) {
    if cs == "" {
        return;
    }
    res.insert(typ.string(), cs);
    res.insert(xhttp::AMZ_CHECKSUM_TYPE.to_string(), typ.obj_type());
}

// ReadCheckSums will read checksums from b and return them.
// Returns whether this is (part of) a multipart checksum.
pub fn read_check_sums(bytes: &[u8], part: i64) -> (Option<HashMap<String, String>>, bool) {
    let mut bytes = bytes;
    let mut is_mp = false;
    let mut res: HashMap<String, String> = HashMap::with_capacity(1);
    while bytes.len() > 0 {
        let (kind, n) = binary_uvarint(bytes);
        if n < 0 {
            break;
        }
        bytes = &bytes[n as usize..];

        let typ = ChecksumType(kind as u32);
        let length = typ.raw_byte_len();
        if length == 0 || bytes.len() < length {
            break;
        }

        let mut cs = base64::engine::general_purpose::STANDARD.encode(&bytes[..length]);
        bytes = &bytes[length..];
        if typ.is(CHECKSUM_MULTIPART) {
            is_mp = true;
            let Some((mp_cs, rest)) = read_multipart_tail(typ, bytes, length, part, cs) else {
                break;
            };
            (cs, bytes) = (mp_cs, rest);
        } else if part > 1 {
            // For non-multipart, checksum is part 1.
            cs = String::new();
        }
        insert_checksum(&mut res, typ, cs);
    }
    (Some(res).filter(|res| res.len() != 0), is_mp)
}

// collectPartChecksums reads `parts` digests of `length` bytes from b into res (one entry per part,
// keyed by the checksum name of typ) and returns the remaining input.
fn collect_part_checksums<'a>(res: &mut Vec<Option<HashMap<String, String>>>, typ: ChecksumType, parts: u64, bytes: &'a [u8], length: usize) -> &'a [u8] {
    let mut bytes = bytes;
    for part in 0..(parts as i64) as usize {
        if bytes.len() < length {
            break;
        }
        while res.len() <= part {
            res.push(None);
        }
        // Read part checksum
        let cs = base64::engine::general_purpose::STANDARD.encode(&bytes[..length]);
        bytes = &bytes[length..];
        res[part].get_or_insert_with(|| HashMap::with_capacity(1)).insert(typ.string(), cs);
    }
    bytes
}

// ReadPartCheckSums will read all part checksums from b and return them.
pub fn read_part_check_sums(bytes: &[u8]) -> Vec<Option<HashMap<String, String>>> {
    let mut bytes = bytes;
    let mut res: Vec<Option<HashMap<String, String>>> = Vec::new();
    while bytes.len() > 0 {
        let (kind, n) = binary_uvarint(bytes);
        if n <= 0 {
            break;
        }
        bytes = &bytes[n as usize..];

        let typ = ChecksumType(kind as u32);
        let length = typ.raw_byte_len();
        if length == 0 || bytes.len() < length {
            break;
        }
        // Skip main checksum
        bytes = &bytes[length..];
        let (parts, n) = binary_uvarint(bytes);
        if n <= 0 {
            break;
        }
        if !typ.is(CHECKSUM_INCLUDES_MULTIPART) {
            continue;
        }

        bytes = &bytes[n as usize..];
        if res.len() == 0 {
            // Never trust the stored count for the allocation: at most one digest per remaining `length` bytes.
            res = vec![None; (parts as usize).min(bytes.len() / length)];
        }
        bytes = collect_part_checksums(&mut res, typ, parts, bytes, length);
    }
    res
}
