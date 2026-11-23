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
use crate::internal::hash::checksum::constants::{BASE_CHECKSUM_TYPES, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT, CHECKSUM_INVALID, CHECKSUM_NONE};
use crate::internal::hash::checksum::checksum_read::{h_get, new_checksum_header};
use crate::internal::hash::checksum::checksum_type::ChecksumType;

// algorithmChecksum returns the checksum type and value selected by the x-amz-checksum-algorithm header.
fn algorithm_checksum(headers: &http::HeaderMap) -> (ChecksumType, String) {
    let mut kind = CHECKSUM_NONE;
    let mut encoded = String::new();
    kind |= new_checksum_header(headers);
    if h_get(headers, xhttp::AMZ_CHECKSUM_TYPE) == xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT {
        if !kind.can_merge() {
            return (CHECKSUM_INVALID, String::new());
        }
        kind |= CHECKSUM_FULL_OBJECT;
    }
    if kind.is_set() {
        let hdr = kind.key();
        encoded = h_get(headers, &hdr);
        if encoded == "" {
            return (CHECKSUM_NONE, String::new());
        }
    }
    (kind, encoded)
}

// checkBaseType notes the checksum header of type c in (t, s); a second one makes the result invalid.
fn check_base_type(headers: &http::HeaderMap, candidate: ChecksumType, found: &mut ChecksumType, text: &mut String) {
    let got = h_get(headers, &candidate.key());
    if got == "" {
        return;
    }
    // If already set, invalid
    if *found != CHECKSUM_NONE {
        *found = CHECKSUM_INVALID;
        *text = String::new();
    } else {
        *found = candidate;
        *text = got;
    }
    if h_get(headers, xhttp::AMZ_CHECKSUM_TYPE) == xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT {
        if !found.can_merge() {
            *found = CHECKSUM_INVALID;
            *text = String::new();
            return;
        }
        *found |= CHECKSUM_FULL_OBJECT;
    }
}

// getContentChecksum returns content checksum type and value.
// Returns ChecksumInvalid if so.
pub(crate) fn read_content_checksum(headers: &http::HeaderMap) -> (ChecksumType, String) {
    if h_get(headers, xhttp::AMZ_CHECKSUM_ALGO) != "" {
        return algorithm_checksum(headers);
    }
    let mut kind = CHECKSUM_NONE;
    let mut encoded = String::new();
    for bt in BASE_CHECKSUM_TYPES.iter().copied() {
        check_base_type(headers, bt, &mut kind, &mut encoded);
    }
    if kind.base().is(CHECKSUM_CRC64_NVME) && h_get(headers, xhttp::AMZ_CHECKSUM_TYPE) == xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE {
        return (CHECKSUM_INVALID, String::new());
    }
    (kind, encoded)
}

// crc64.Update(crc, tab, p)
pub(super) fn crc64_update(state: u64, data: &[u8]) -> u64 {
    let table = &*CRC64_TABLE;
    let mut crc = !state;
    for &byte in data {
        crc = table[((crc as u8) ^ byte) as usize] ^ (crc >> 8);
    }
    !crc
}
