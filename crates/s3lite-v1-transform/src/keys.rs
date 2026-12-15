//! Object keys, sealing keys and sealed values (nodes 3 section 3 and 3A section 3).

use crate::context;
use crate::encryption::CURRENT_SEAL;
use hmac::{Hmac, KeyInit, Mac};
use s3lite_sio::{Config, VERSION10, VERSION20};
use s3lite_stored_model::{KeyBinding, SealAlgorithm, SealedField, SealedKey, SecretKey, SseKind, TransformError};
use sha2::{Digest, Sha256};

fn mac(key: &SecretKey, parts: &[&[u8]]) -> SecretKey {
    let mut mac = <Hmac<Sha256>>::new_from_slice(&key.0).expect("any key length");
    for part in parts {
        mac.update(part);
    }
    SecretKey(mac.finalize().into_bytes().into())
}

pub(crate) fn object_key(external: &SecretKey, random: &[u8; 32]) -> SecretKey {
    mac(external, &[b"object-encryption-key generation", random])
}

pub(crate) fn part_key(object_key: &SecretKey, part_number: u32) -> SecretKey {
    mac(object_key, &[&part_number.to_le_bytes()])
}

fn field_key(object_key: &SecretKey, field: SealedField) -> SecretKey {
    let label: &[u8] = match field {
        SealedField::ETag => b"SSE-etag",
        SealedField::Checksum => b"object-checksum",
        SealedField::CompressionIndex => b"compression-index",
    };
    mac(object_key, &[label])
}

fn sealing_key(binding: &KeyBinding<'_>, algorithm: SealAlgorithm, iv: &[u8; 32]) -> Result<SecretKey, TransformError> {
    match algorithm {
        SealAlgorithm::DareHmacSha256 => Ok(current_sealing_key(binding, iv)),
        SealAlgorithm::LegacyDareSha256 => legacy_sealing_key(binding, iv),
    }
}

fn current_sealing_key(binding: &KeyBinding<'_>, iv: &[u8; 32]) -> SecretKey {
    let domain: &[u8] = match binding.kind {
        SseKind::Customer => b"SSE-C",
        SseKind::Managed => b"SSE-S3",
        SseKind::Kms => b"SSE-KMS",
    };
    let path = context::path(binding.address.bucket, binding.address.object);
    mac(
        binding.external,
        &[iv, domain, CURRENT_SEAL.as_bytes(), path.as_bytes()],
    )
}

fn legacy_sealing_key(binding: &KeyBinding<'_>, iv: &[u8; 32]) -> Result<SecretKey, TransformError> {
    if binding.kind != SseKind::Customer {
        return Err(TransformError::Unsupported("legacy seal algorithm"));
    }
    let digest = Sha256::new()
        .chain_update(binding.external.0)
        .chain_update(iv)
        .finalize();
    Ok(SecretKey(digest.into()))
}

/// A DARE 2.0 stream of the value.
fn sealed_stream(key: &SecretKey, value: &[u8]) -> Vec<u8> {
    let config = Config {
        key: key.0.to_vec(),
        min_version: VERSION20,
        max_version: VERSION20,
        ..Config::default()
    };
    let mut sealed = Vec::new();
    let mut source = value;
    s3lite_sio::encrypt(&mut sealed, &mut source, config).expect("memory takes every value");
    sealed
}

fn opened_stream(key: &SecretKey, sealed: &[u8], min_version: u8) -> Result<Vec<u8>, TransformError> {
    let config = Config {
        key: key.0.to_vec(),
        min_version,
        max_version: VERSION20,
        ..Config::default()
    };
    s3lite_sio::decrypt_buffer(Vec::new(), sealed, config).map_err(|_| TransformError::NotAuthentic)
}

pub(crate) fn seal_object_key(binding: &KeyBinding<'_>, object_key: &SecretKey, iv: [u8; 32]) -> SealedKey {
    let sealed = sealed_stream(&current_sealing_key(binding, &iv), &object_key.0)
        .try_into()
        .expect("one package of 32 bytes is 64");
    SealedKey {
        algorithm: SealAlgorithm::DareHmacSha256,
        iv,
        sealed,
    }
}

pub(crate) fn open_object_key(binding: &KeyBinding<'_>, sealed: &SealedKey) -> Result<SecretKey, TransformError> {
    let sealing = sealing_key(binding, sealed.algorithm, &sealed.iv)?;
    let min_version = match sealed.algorithm {
        SealAlgorithm::DareHmacSha256 => VERSION20,
        SealAlgorithm::LegacyDareSha256 => VERSION10,
    };
    let key = opened_stream(&sealing, &sealed.sealed, min_version)?;
    Ok(SecretKey(key.try_into().expect("64 sealed bytes hold 32")))
}

pub(crate) fn seal_value(object_key: &SecretKey, field: SealedField, value: &[u8]) -> Vec<u8> {
    if value.is_empty() {
        return Vec::new();
    }
    sealed_stream(&field_key(object_key, field), value)
}

pub(crate) fn open_value(object_key: &SecretKey, field: SealedField, sealed: &[u8]) -> Result<Vec<u8>, TransformError> {
    if sealed.is_empty() {
        return Ok(Vec::new());
    }
    opened_stream(&field_key(object_key, field), sealed, VERSION10)
}
