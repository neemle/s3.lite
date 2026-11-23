use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use base64::Engine;
use crate::jwt::parser::jwtgo::jwtgo;
use crate::jwt::parser::jsonparser::jsonparser;
use crate::jwt::parser::crypto_hash::CryptoHash;
use crate::jwt::parser::signing_method_hmac::SigningMethodHMAC;
use crate::jwt::parser::constants::{BASE64_BUFFER_SIZE, BASE64_BUF_POOL, HMAC_SIGNERS};
use crate::jwt::parser::parse_unverified::parse_unverified_map_claims;
use crate::jwt::parser::standard_claims::StandardClaims;
use crate::jwt::parser::map_claims::MapClaims;

/// init - Go's package init(): builds the buffer pool and the signer table (both are built on first use otherwise).
pub fn init() {
    LazyLock::force(&BASE64_BUF_POOL);
    LazyLock::force(&HMAC_SIGNERS);
}

/// claim_string - the member must be a JSON string.
pub(super) fn claim_string(name: &str, value: &[u8], data_type: jsonparser::ValueType) -> Result<String> {
    if data_type != jsonparser::ValueType::String {
        return Err(anyhow!("{}: Expected string", name));
    }
    jsonparser::parse_string(value)
}

/// claim_number - the member must be a JSON number.
pub(super) fn claim_number(name: &str, value: &[u8], data_type: jsonparser::ValueType) -> Result<i64> {
    if data_type != jsonparser::ValueType::Number {
        return Err(anyhow!("{}: Expected number", name));
    }
    jsonparser::parse_int(value)
}

// NewStandardClaims - initializes standard claims
pub fn new_standard_claims() -> Box<StandardClaims> {
    Box::new(StandardClaims::default())
}

// NewMapClaims - Initializes a new map claims
pub fn new_map_claims() -> Box<MapClaims> {
    Box::new(MapClaims {
        access_key: String::new(),
        map_claims: jwtgo::MapClaims::new(),
    })
}

pub(super) fn borrow_hasher_bufs() -> (Box<Vec<u8>>, Box<Vec<u8>>) {
    (BASE64_BUF_POOL.get_value(), BASE64_BUF_POOL.get_value())
}

// ParseWithStandardClaims - parse the token string, valid methods.
pub fn parse_with_standard_claims(token_str: &str, claims: &mut StandardClaims, key: Option<&[u8]>) -> Result<()> {
    // Key is not provided.
    let Some(key) = key else {
        // keyFunc was not provided, return error.
        return Err(anyhow::Error::new(jwtgo::new_validation_error(
            "no key was provided.",
            jwtgo::VALIDATION_ERROR_UNVERIFIABLE,
        )));
    };

    let (mut bufp, mut token_buf) = borrow_hasher_bufs();
    // defer base64BufPool.Put(bufp); defer base64BufPool.Put(tokenBuf)
    let res = verify_standard_claims_token(token_str, claims, key, &mut bufp, &mut token_buf);
    BASE64_BUF_POOL.put(bufp);
    BASE64_BUF_POOL.put(token_buf);
    res
}

/// verify_standard_claims_token - parses the token into `claims`, checks its HMAC signature and validates the claims.
fn verify_standard_claims_token(
    token_str: &str,
    claims: &mut StandardClaims,
    key: &[u8],
    bufp: &mut [u8],
    token_buf: &mut [u8],
) -> Result<()> {
    let token = truncated_token(token_str, token_buf);
    let [signing_input, signature] = split_signature(&token)?;
    let signer = parse_unverified_standard_claims(&token, claims, bufp)?;
    let n = base64_decode_bytes(signature, bufp)?;
    verify_hmac(signer, key, signing_input, &bufp[..n])?;

    if claims.access_key == "" && claims.standard_claims.subject == "" {
        return Err(anyhow::Error::new(jwtgo::new_validation_error(
            "accessKey/sub missing",
            jwtgo::VALIDATION_ERROR_CLAIMS_INVALID,
        )));
    }

    // Signature is valid, lets validate the claims for
    // other fields such as expiry etc.
    claims.valid()
}

// ParseUnverifiedStandardClaims - WARNING: Don't use this method unless you know what you're doing
//
// This method parses the token but doesn't validate the signature. It's only
// ever useful in cases where you know the signature is valid (because it has
// been checked previously in the stack) and you want to extract values from
// it.
pub fn parse_unverified_standard_claims(
    token: &[u8],
    claims: &mut StandardClaims,
    buffer: &mut [u8],
) -> Result<&'static SigningMethodHMAC> {
    let (alg, payload) = decode_unverified_parts(token, buffer)?;
    claims.unmarshal_json(payload).map_err(malformed_token)?;
    find_signer(&alg)
}

// ParseWithClaims - parse the token string, valid methods.
pub fn parse_with_claims(
    token_str: &str,
    claims: &mut MapClaims,
    fn_: Option<&dyn Fn(&MapClaims) -> Result<Vec<u8>>>,
) -> Result<()> {
    // Key lookup function has to be provided.
    let Some(fn_) = fn_ else {
        // keyFunc was not provided, return error.
        return Err(anyhow::Error::new(jwtgo::new_validation_error(
            "no Keyfunc was provided.",
            jwtgo::VALIDATION_ERROR_UNVERIFIABLE,
        )));
    };

    let (mut bufp, mut token_buf) = borrow_hasher_bufs();
    let res = verify_map_claims_token(token_str, claims, fn_, &mut bufp, &mut token_buf);
    BASE64_BUF_POOL.put(bufp);
    BASE64_BUF_POOL.put(token_buf);
    res
}

/// verify_map_claims_token - parses the token into `claims`, checks its HMAC signature and validates the claims.
fn verify_map_claims_token(
    token_str: &str,
    claims: &mut MapClaims,
    fn_: &dyn Fn(&MapClaims) -> Result<Vec<u8>>,
    bufp: &mut [u8],
    token_buf: &mut [u8],
) -> Result<()> {
    let token = truncated_token(token_str, token_buf);
    let [signing_input, signature] = split_signature(&token)?;
    let signer = parse_unverified_map_claims(&token, claims, bufp)?;
    let n = base64_decode_bytes(signature, bufp)?;
    resolve_access_key(claims)?;

    // Lookup key from claims, claims may not be valid and may return
    // invalid key which is okay as the signature verification will fail.
    let key = fn_(claims)?;
    verify_hmac(signer, &key, signing_input, &bufp[..n])?;

    // Signature is valid, lets validate the claims for
    // other fields such as expiry etc.
    claims.valid()
}

/// resolve_access_key - takes the access key from the "accessKey" claim, falling back to "sub".
fn resolve_access_key(claims: &mut MapClaims) -> Result<()> {
    let (value, ok) = claims.lookup("accessKey");
    claims.access_key = value;
    if ok {
        return Ok(());
    }
    let (value, ok) = claims.lookup("sub");
    claims.access_key = value;
    if ok {
        return Ok(());
    }
    Err(anyhow::Error::new(jwtgo::new_validation_error(
        "accessKey/sub missing",
        jwtgo::VALIDATION_ERROR_CLAIMS_INVALID,
    )))
}

/// truncated_token - copies the token into the pooled buffer (truncated to its size) and returns it.
pub(super) fn truncated_token(token_str: &str, token_buf: &mut [u8]) -> Vec<u8> {
    let source = token_str.as_bytes();
    let n = std::cmp::min(source.len(), BASE64_BUFFER_SIZE);
    token_buf[..n].copy_from_slice(&source[..n]);
    token_buf[..n].to_vec()
}

/// hmac_matches - `sig` is the HMAC (hash `M`) of `signing_input` under `key`, compared in constant time.
fn hmac_matches<M: hmac::Mac + hmac::digest::KeyInit>(key: &[u8], signing_input: &[u8], signal: &[u8]) -> bool {
    let mut mac = crate::mac::keyed_mac::<M>(key);
    mac.update(signing_input);
    mac.verify_slice(signal).is_ok()
}

/// verify_hmac - checks that `sig` is the HMAC of `signing_input` under `key`.
pub(super) fn verify_hmac(signer: &SigningMethodHMAC, key: &[u8], signing_input: &[u8], signal: &[u8]) -> Result<()> {
    let valid = match signer.hash {
        CryptoHash::SHA256 => hmac_matches::<hmac::Hmac<sha2::Sha256>>(key, signing_input, signal),
        CryptoHash::SHA384 => hmac_matches::<hmac::Hmac<sha2::Sha384>>(key, signing_input, signal),
        CryptoHash::SHA512 => hmac_matches::<hmac::Hmac<sha2::Sha512>>(key, signing_input, signal),
    };
    if valid {
        Ok(())
    } else {
        Err(jwtgo::err_signature_invalid())
    }
}

/// malformed_token - wraps a decoding error into a "malformed" validation error.
pub(super) fn malformed_token<E: std::fmt::Display>(err: E) -> anyhow::Error {
    anyhow::Error::new(jwtgo::ValidationError {
        inner: Some(err.to_string()),
        errors: jwtgo::VALIDATION_ERROR_MALFORMED,
        text: String::new(),
    })
}

/// split_token - the header, payload and signature segments; a token without exactly two dots has an invalid signature.
pub(super) fn split_token(token: &[u8]) -> Result<[&[u8]; 3]> {
    let mut segments = token.split(|&byte| byte == b'.');
    match (segments.next(), segments.next(), segments.next(), segments.next()) {
        (Some(header), Some(payload), Some(signature), None) => Ok([header, payload, signature]),
        _ => Err(jwtgo::err_signature_invalid()),
    }
}

/// split_signature - the signing input (`header.payload`) and the signature segment of a token.
pub(super) fn split_signature(token: &[u8]) -> Result<[&[u8]; 2]> {
    let [_, _, signature] = split_token(token)?;
    Ok([&token[..token.len() - signature.len() - 1], signature])
}

/// decode_unverified_parts - splits the token and decodes the header and the payload without verifying anything.
/// Returns the header's "alg" value and the decoded payload.
pub(super) fn decode_unverified_parts<'a>(token: &[u8], buffer: &'a mut [u8]) -> Result<(Vec<u8>, &'a [u8])> {
    let [header, payload, _] = split_token(token)?;

    let n = base64_decode_bytes(header, buffer).map_err(malformed_token)?;
    let (header_dec, buffer) = buffer.split_at_mut(n);
    let (alg, _, _) = jsonparser::get_value(header_dec, "alg").map_err(malformed_token)?;
    let n = base64_decode_bytes(payload, buffer).map_err(malformed_token)?;
    Ok((alg, &buffer[..n]))
}

/// find_signer - the HMAC signing method registered under the algorithm name `alg`.
pub(super) fn find_signer(alg: &[u8]) -> Result<&'static SigningMethodHMAC> {
    HMAC_SIGNERS.iter().find(|signer| alg == signer.name.as_bytes()).ok_or_else(|| {
        anyhow::Error::new(jwtgo::new_validation_error(
            &format!("signing method ({}) is unavailable.", String::from_utf8_lossy(alg)),
            jwtgo::VALIDATION_ERROR_UNVERIFIABLE,
        ))
    })
}

// base64DecodeBytes returns the bytes represented by the base64 string s.
pub fn base64_decode_bytes(bytes: &[u8], buffer: &mut [u8]) -> Result<usize> {
    // base64.RawURLEncoding.Decode(buf, b)
    let dec = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(bytes)?;
    if dec.len() > buffer.len() {
        bail!("illegal base64 data at input byte {}", buffer.len());
    }
    buffer[..dec.len()].copy_from_slice(&dec);
    Ok(dec.len())
}
