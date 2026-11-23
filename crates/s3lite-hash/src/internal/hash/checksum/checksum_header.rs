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
use crate::internal::hash::checksum::constants::{BASE_CHECKSUM_TYPES, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_MULTIPART, CHECKSUM_NONE, CHECKSUM_TRAILING};
use crate::internal::hash::checksum::checksum_read::{binary_uvarint, h_get, new_checksum_type};
use crate::internal::hash::checksum::algorithm_checksum::read_content_checksum;
use crate::internal::hash::checksum::checksum_type::ChecksumType;
use crate::internal::hash::checksum::checksum::Checksum;

// NewChecksumWithType is similar to NewChecksumString but expects input algo of ChecksumType.
pub(crate) fn new_checksum_with_type(alg: ChecksumType, value: &str) -> Option<Checksum> {
    let mut alg = alg;
    let mut value = value.to_string();
    if !alg.is_set() {
        return None;
    }
    let mut want_parts: i64 = 0;
    if value.contains('-') {
        let val_split: Vec<&str> = value.split('-').collect();
        if val_split.len() != 2 {
            return None;
        }
        let n_parts = val_split[1].parse::<i64>().ok()?;
        value = val_split[0].to_string();
        alg |= CHECKSUM_MULTIPART;
        want_parts = n_parts;
    }
    let bvalue = base64::engine::general_purpose::STANDARD.decode(&value).ok()?;
    let checksum = Checksum { type_: alg, encoded: value, raw: bvalue, want_parts: want_parts };
    if !checksum.valid() {
        return None;
    }
    Some(checksum)
}

// NewChecksumString returns a new checksum from specified algorithm and base64 encoded value.
pub fn new_checksum_string(alg: &str, value: &str) -> Option<Checksum> {
    new_checksum_with_type(new_checksum_type(alg, ""), value)
}

// readWantParts reads the part count that follows the main checksum of a multipart checksum
// and validates it against the remaining input.
fn read_want_parts(typ: ChecksumType, bytes: &[u8], length: usize) -> Option<i64> {
    let (parts, n) = binary_uvarint(bytes);
    if n <= 0 {
        return None;
    }
    let bytes = &bytes[n as usize..];
    if typ.is(CHECKSUM_INCLUDES_MULTIPART) {
        // A corrupt count must not wrap around to a small length.
        match (parts as usize).checked_mul(length) {
            Some(want_len) if want_len <= bytes.len() => {}
            _ => return None,
        }
    }
    Some(parts as i64)
}

// ChecksumFromBytes reconstructs a Checksum struct from the serialized bytes created in AppendTo()
// Returns nil if the bytes are invalid or empty.
// AppendTo() can append a serialized Checksum to another already-serialized Checksum,
// however, in practice, we only use one at a time.
// ChecksumFromBytes only returns the first one and no part checksums.
pub fn checksum_from_bytes(bytes: &[u8]) -> Option<Checksum> {
    let mut bytes = bytes;
    if bytes.len() == 0 {
        return None;
    }

    // Read checksum type
    let (kind, n) = binary_uvarint(bytes);
    if n <= 0 {
        return None;
    }
    bytes = &bytes[n as usize..];

    let typ = ChecksumType(kind as u32);
    let length = typ.raw_byte_len();
    if length == 0 || bytes.len() < length {
        return None;
    }

    // Read raw checksum bytes
    let raw = bytes[..length].to_vec();
    bytes = &bytes[length..];

    let mut checksum = Checksum {
        type_: typ,
        raw: raw.clone(),
        encoded: base64::engine::general_purpose::STANDARD.encode(&raw),
        want_parts: 0,
    };

    // Handle multipart checksums
    if typ.is(CHECKSUM_MULTIPART) {
        checksum.want_parts = read_want_parts(typ, bytes, length)?;
    }

    Some(checksum)
}

// TransferChecksumHeader will transfer any checksum value that has been checked.
// If checksum was trailing, they must have been added to the trailer (the request's trailing headers).
// `w` is the response header map, `r` the request headers.
pub fn transfer_checksum_header(w: &mut http::HeaderMap, source: &http::HeaderMap, trailer: Option<&http::HeaderMap>) {
    let Ok(Some(checksum)) = get_content_checksum(source) else { return };
    let key = checksum.type_.key();
    if checksum.type_.is(CHECKSUM_TRAILING) {
        let value = trailer.map(|trailer| h_get(trailer, &key)).unwrap_or_default();
        if value != "" {
            set_header(w, &key, &value);
        }
        return;
    }
    set_header(w, &key, &checksum.encoded);
}

// w.Set(k, v) on the response header map; a name or value `http` rejects is not set.
fn set_header(w: &mut http::HeaderMap, key: &str, value: &str) {
    if let (Ok(key), Ok(value)) = (http::HeaderName::from_bytes(key.as_bytes()), http::HeaderValue::from_str(value)) {
        w.insert(key, value);
    }
}

// AddChecksumHeader will transfer any checksum value that has been checked.
pub fn add_checksum_header(w: &mut http::HeaderMap, checksums: &HashMap<String, String>) {
    for (k, value) in checksums.iter() {
        if k == xhttp::AMZ_CHECKSUM_TYPE {
            set_header(w, xhttp::AMZ_CHECKSUM_TYPE, value);
            continue;
        }
        if let Some(checksum) = new_checksum_string(k, value) {
            set_header(w, &checksum.type_.key(), value);
        }
    }
}

pub fn is_supported_checksum_header(name: &str) -> bool {
    if name.eq_ignore_ascii_case(xhttp::AMZ_CHECKSUM_ALGO) || name.eq_ignore_ascii_case(xhttp::AMZ_CHECKSUM_TYPE) || name.eq_ignore_ascii_case(xhttp::AMZ_CHECKSUM_MODE) {
        return true;
    }
    for checksum_type in BASE_CHECKSUM_TYPES.iter() {
        if name.eq_ignore_ascii_case(&checksum_type.key()) {
            return true;
        }
    }
    false
}

pub fn has_unsupported_checksum_header(headers: &http::HeaderMap) -> bool {
    for name in headers.keys() {
        let name = name.as_str();
        if name.to_lowercase().starts_with("x-amz-checksum-") && !is_supported_checksum_header(name) {
            return true;
        }
    }
    false
}

// recordTrailerHeader records the checksum advertised by one x-amz-trailer header entry in res.
// It reports whether that entry duplicates a checksum recorded before.
fn record_trailer_header(headers: &http::HeaderMap, header: &str, res: &mut Option<Checksum>) -> Result<bool> {
    let mut duplicates = false;
    for kind in BASE_CHECKSUM_TYPES.iter().copied() {
        if !kind.key().eq_ignore_ascii_case(header) {
            continue;
        }
        duplicates = res.is_some();
        // A checksum can be advertised via x-amz-trailer while its
        // value is still delivered in the request headers. The AWS
        // Java SDK v2 does this on chunked (aws-chunked) uploads:
        // it sends STREAMING-AWS4-HMAC-SHA256-PAYLOAD (no trailer),
        // puts the precomputed value in x-amz-checksum-*, yet still
        // lists it in x-amz-trailer, so no trailer ever arrives.
        // When the value is present as a header, honor it directly
        // instead of waiting for a trailer that will never be read.
        let value = h_get(headers, &kind.key());
        if value == "" {
            *res = new_checksum_with_type(kind | CHECKSUM_TRAILING, "");
            continue;
        }
        *res = new_checksum_with_type(kind, &value);
        if res.is_none() {
            // The value is supplied in the header but does
            // not parse. A malformed client-supplied checksum
            // is an error, not a reason to skip validation.
            return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
        }
    }
    Ok(duplicates)
}

// applyChecksumTypeHeader merges the x-amz-checksum-type header into the checksum type.
fn apply_checksum_type_header(headers: &http::HeaderMap, mut res: Checksum) -> Result<Checksum> {
    let ty = h_get(headers, xhttp::AMZ_CHECKSUM_TYPE);
    if ty == xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT {
        if !res.type_.can_merge() {
            return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
        }
        res.type_ |= CHECKSUM_FULL_OBJECT;
    } else if ty == xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE {
        if res.type_.base().is(CHECKSUM_CRC64_NVME) {
            return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
        }
    } else if ty != "" {
        return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
    }
    Ok(res)
}

// trailerChecksum returns the checksum advertised by the x-amz-trailer headers, if any.
fn trailer_checksum(headers: &http::HeaderMap, trailing: &[&str]) -> Result<Option<Checksum>> {
    let mut res: Option<Checksum> = None;
    for header in trailing.iter().flat_map(|headers| headers.split(',')) {
        let header = header.trim();
        let duplicates = record_trailer_header(headers, header, &mut res)?;
        if header.to_lowercase().starts_with("x-amz-checksum-") && !is_supported_checksum_header(header) {
            return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
        }
        if duplicates {
            return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
        }
    }
    res.map(|res| apply_checksum_type_header(headers, res)).transpose()
}

// GetContentChecksum returns content checksum.
// Returns ErrInvalidChecksum if so.
// Returns nil, nil if no checksum.
pub fn get_content_checksum(headers: &http::HeaderMap) -> Result<Option<Checksum>> {
    if has_unsupported_checksum_header(headers) {
        return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
    }
    let trailing: Vec<&str> = headers.get_all(xhttp::AMZ_TRAILER).iter().filter_map(|value| value.to_str().ok()).collect();
    if let Some(res) = trailer_checksum(headers, &trailing)? {
        return Ok(Some(res));
    }
    let (kind, encoded) = read_content_checksum(headers);
    if kind == CHECKSUM_NONE {
        return Ok(None);
    }
    new_checksum_with_type(kind, &encoded)
        .map(Some)
        .ok_or_else(|| Error::from(ERR_INVALID_CHECKSUM.clone()))
}
