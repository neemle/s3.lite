use anyhow::anyhow;
use crate::prelude::Result;
use base64::Engine;
use hmac::{Hmac, Mac};
use md5::Digest;
use crate::internal::etag::etag::ETag;
use crate::internal::etag::etag::constants::{CONTENT_MD5, DARE_HEADER_SIZE, DARE_TAG_SIZE};

// FromContentMD5 decodes and returns the Content-MD5
// as ETag, if set. If no Content-MD5 header is set
// it returns an empty ETag and no error.
pub fn from_content_md5(headers: &http::HeaderMap) -> Result<ETag> {
    let Some(header) = headers.get(CONTENT_MD5) else {
        return Ok(ETag(Vec::new()));
    };
    let v0 = header.to_str().unwrap_or("");
    if v0 == "" {
        return Err(anyhow!("etag: content-md5 is set but contains no value"));
    }
    let decoded = base64::engine::general_purpose::STANDARD.decode(v0)?;
    if decoded.len() != 16 {
        return Err(anyhow!("etag: invalid content-md5"));
    }
    Ok(ETag(decoded))
}

// ContentMD5Requested - for http.request.header is not request Content-Md5
pub fn content_md5_requested(headers: &http::HeaderMap) -> bool {
    headers.contains_key(CONTENT_MD5)
}

// Multipart computes an S3 multipart ETag given a list of
// S3 singlepart ETags. It returns nil if the list of
// ETags is empty.
//
// Any encrypted or multipart ETag will be ignored and not
// used to compute the returned ETag.
pub fn multipart(etags: &[ETag]) -> ETag {
    if etags.len() == 0 {
        return ETag(Vec::new());
    }

    let mut n: i64 = 0;
    let mut hasher = md5::Md5::new();
    for etag in etags {
        if !etag.is_multipart() && !etag.is_encrypted() {
            hasher.update(&etag.0);
            n += 1;
        }
    }
    let mut etag: Vec<u8> = hasher.finalize().to_vec();
    etag.push(b'-');
    etag.extend_from_slice(n.to_string().as_bytes());
    ETag(etag)
}

// Set adds the ETag to the HTTP headers. It overwrites any
// existing ETag entry.
//
// Due to legacy S3 clients, that make incorrect assumptions
// about HTTP headers, Set should be used instead of
// http.Header.Set(...). Otherwise, some S3 clients will not
// able to extract the ETag.
pub fn set(etag: &ETag, headers: &mut http::HeaderMap) {
    // Some (broken) S3 clients expect an ETag in double quotes. The header name is case-insensitive in
    // `http::HeaderMap` (the wire writer decides the casing), the value is the quoted ETag.
    if let Ok(value) = http::HeaderValue::from_str(&format!("\"{}\"", etag.string())) {
        headers.insert(http::header::ETAG, value);
    }
}

// Get extracts and parses an ETag from the given HTTP headers.
// It returns an error when the HTTP headers do not contain
// an ETag entry or when the ETag is malformed.
//
// Get only accepts AWS S3 compatible ETags - i.e. no
// encrypted ETags - and therefore is stricter than Parse.
pub fn get_value(headers: &http::HeaderMap) -> Result<ETag> {
    const STRICT: bool = true;
    match headers.get(http::header::ETAG) {
        None => Err(anyhow!("etag: HTTP header does not contain an ETag")),
        Some(value) => parse(value.to_str().unwrap_or(""), STRICT),
    }
}

// Equal returns true if and only if the two ETags are
// identical.
pub fn equal(left: &ETag, right: &ETag) -> bool {
    left.0 == right.0
}

// Decrypt decrypts the ETag with the given key.
//
// If the ETag is not encrypted, Decrypt returns
// the ETag unmodified.
pub fn decrypt(key: &[u8], etag: ETag) -> Result<ETag> {
    const HMAC_CONTEXT: &str = "SSE-etag";

    if !etag.is_encrypted() {
        return Ok(etag);
    }
    let mut mac = <Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(HMAC_CONTEXT.as_bytes());
    let decryption_key: [u8; 32] = mac.finalize().into_bytes().into();

    // sio.DecryptBuffer(plaintext, etag, sio.Config{Key: decryptionKey})
    Ok(ETag(dare_decrypt_buffer(&decryption_key, &etag.0)?))
}

// darePackageSize validates the header of the package at the start of rest and returns
// its payload size and its total size (header + payload + tag).
fn dare_package_size(rest: &[u8]) -> Result<(usize, usize)> {
    if rest.len() < DARE_HEADER_SIZE {
        return Err(anyhow!("sio: unexpected EOF"));
    }
    let version = rest[0];
    if version != 0x10 && version != 0x20 {
        return Err(anyhow!("sio: unsupported version"));
    }
    let payload = u16::from_le_bytes([rest[2], rest[3]]) as usize + 1;
    let total = DARE_HEADER_SIZE + payload + DARE_TAG_SIZE;
    if rest.len() < total {
        return Err(anyhow!("sio: unexpected EOF"));
    }
    Ok((payload, total))
}

// dareNonce checks the sequence of the package at the start of rest and returns its AEAD nonce
// and whether it is the final package (DARE 2.0 only).
fn dare_nonce(rest: &[u8], payload: usize, seq: u32, ref_nonce: &mut Option<[u8; 12]>) -> Result<([u8; 12], bool)> {
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&rest[4..16]);
    if rest[0] != 0x20 {
        if u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) != seq {
            return Err(anyhow!("sio: sequence number mismatch"));
        }
        return Ok((nonce_bytes, false));
    }
    let is_final = rest[4] & 0x80 != 0;
    let mut want = *ref_nonce.get_or_insert(nonce_bytes);
    if is_final {
        want[0] |= 0x80;
    }
    if want != nonce_bytes {
        return Err(anyhow!("sio: sequence number mismatch"));
    }
    if !is_final && payload != 1 << 16 {
        return Err(anyhow!("sio: payload too short"));
    }
    let n = u32::from_le_bytes([nonce_bytes[8], nonce_bytes[9], nonce_bytes[10], nonce_bytes[11]]) ^ seq;
    nonce_bytes[8..12].copy_from_slice(&n.to_le_bytes());
    Ok((nonce_bytes, is_final))
}

// dareOpen authenticates and decrypts one package payload with the cipher suite named in its header.
fn dare_open(key: &[u8; 32], cipher: u8, nonce_bytes: &[u8; 12], message: aes_gcm::aead::Payload<'_, '_>) -> Result<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    let nonce = nonce_bytes.into();
    match cipher {
        0 => aes_gcm::Aes256Gcm::new(key.into()).decrypt(nonce, message),
        1 => chacha20poly1305::ChaCha20Poly1305::new(key.into()).decrypt(nonce, message),
        _ => return Err(anyhow!("sio: unsupported cipher suite")),
    }
    .map_err(|_| anyhow!("sio: data is not authentic"))
}

fn dare_decrypt_buffer(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut rest = data;
    let (mut seq, mut final_seen, mut version2) = (0u32, false, false);
    let mut ref_nonce: Option<[u8; 12]> = None;
    while !rest.is_empty() {
        if final_seen {
            return Err(anyhow!("sio: unexpected data after final package"));
        }
        let (payload, total) = dare_package_size(rest)?;
        let (nonce_bytes, is_final) = dare_nonce(rest, payload, seq, &mut ref_nonce)?;
        let message = aes_gcm::aead::Payload { msg: &rest[DARE_HEADER_SIZE..total], aad: &rest[0..4] };
        out.extend_from_slice(&dare_open(key, rest[1], &nonce_bytes, message)?);
        version2 = rest[0] == 0x20;
        rest = &rest[total..];
        seq = seq.wrapping_add(1);
        final_seen = is_final;
    }
    if version2 && !final_seen {
        // truncated stream: the final package is missing
        return Err(anyhow!("sio: unexpected EOF"));
    }
    Ok(out)
}

// Parse parses s as an S3 ETag, returning the result.
// The string can be an encrypted, singlepart
// or multipart S3 ETag. It returns an error if s is
// not a valid textual representation of an ETag.
pub fn parse_text(text: &str) -> Result<ETag> {
    const STRICT: bool = false;
    parse(text, STRICT)
}

// parse parse s as an S3 ETag, returning the result.
// It operates in one of two modes:
//   - strict
//   - non-strict
//
// In strict mode, parse only accepts ETags that
// are AWS S3 compatible. In particular, an AWS
// S3 ETag always consists of a 128 bit checksum
// value and an optional -<part-number> suffix.
// Therefore, s must have the following form in
// strict mode:  <32-hex-characters>[-<integer>]
//
// In non-strict mode, parse also accepts ETags
// that are not AWS S3 compatible - e.g. encrypted
// ETags.
pub fn parse(text: &str, strict: bool) -> Result<ETag> {
    let mut text = text;
    // An S3 ETag may be a double-quoted string.
    // Therefore, we remove double quotes at the
    // start and end, if any.
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        text = &text[1..text.len() - 1];
    }

    // An S3 ETag may be a multipart ETag that
    // contains a '-' followed by a number.
    // If the ETag does not a '-' is either
    // a singlepart or encrypted ETag.
    let n = match text.find('-') {
        None => {
            let etag = hex::decode(text)?;
            if strict && etag.len() != 16 {
                // AWS S3 ETags are always 128 bit long
                return Err(anyhow!("etag: invalid length {}", etag.len()));
            }
            return Ok(ETag(etag));
        }
        Some(n) => n,
    };

    let (prefix, suffix) = (&text[..n], &text[n..]);
    if prefix.len() != 32 {
        return Err(anyhow!("etag: invalid prefix length {}", prefix.len()));
    }
    if suffix.len() <= 1 {
        return Err(anyhow!("etag: suffix is not a part number"));
    }

    let mut etag = hex::decode(prefix)?;
    let part_number: isize = suffix[1..].parse()?; // suffix[0] == '-' Therefore, we start parsing at suffix[1]
    if strict && (part_number <= 0 || part_number > 10000) {
        return Err(anyhow!("etag: invalid part number {}", part_number));
    }
    etag.extend_from_slice(suffix.as_bytes());
    Ok(ETag(etag))
}

#[cfg(test)]
#[path = "content_dare_tests.rs"]
mod content_dare_tests;
