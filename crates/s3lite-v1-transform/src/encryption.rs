//! The encryption entries of a version (node 3A section 2).

use crate::context;
use crate::entries::{Internal, entry};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use s3lite_stored_model::{
    EncryptionRecord, Entries, KmsContext, KmsDataKey, SealAlgorithm, SealedKey, SseKind, TransformError,
};

const IV: &str = "Server-Side-Encryption-Iv";
const ALGORITHM: &str = "Server-Side-Encryption-Seal-Algorithm";
const CUSTOMER_KEY: &str = "Server-Side-Encryption-Sealed-Key";
const MANAGED_KEY: &str = "Server-Side-Encryption-S3-Sealed-Key";
const KMS_KEY: &str = "Server-Side-Encryption-Kms-Sealed-Key";
const KEY_ID: &str = "Server-Side-Encryption-S3-Kms-Key-Id";
const DATA_KEY: &str = "Server-Side-Encryption-S3-Kms-Sealed-Key";
const CONTEXT: &str = "Server-Side-Encryption-Context";
const MULTIPART: &str = "Encrypted-Multipart";

pub(crate) const CURRENT_SEAL: &str = "DAREv2-HMAC-SHA256";
const LEGACY_SEAL: &str = "DARE-SHA256";

pub(crate) fn read(stored: &Internal<'_>) -> Result<Option<EncryptionRecord>, TransformError> {
    let found = [
        (SseKind::Kms, KMS_KEY),
        (SseKind::Managed, MANAGED_KEY),
        (SseKind::Customer, CUSTOMER_KEY),
    ]
    .into_iter()
    .find_map(|(kind, name)| stored.get(name).map(|sealed| (kind, sealed)));
    let Some((kind, sealed)) = found else {
        return without_sealed_key(stored);
    };
    let key = SealedKey {
        algorithm: algorithm(stored, kind)?,
        iv: fixed(stored.get(IV), "iv")?,
        sealed: fixed(Some(sealed), "sealed key")?,
    };
    Ok(Some(EncryptionRecord {
        kind,
        key,
        data_key: match kind {
            SseKind::Customer => None,
            SseKind::Managed | SseKind::Kms => data_key(stored)?,
        },
        context: client_context(stored, kind)?,
        multipart: stored.get(MULTIPART).is_some(),
    }))
}

fn client_context(stored: &Internal<'_>, kind: SseKind) -> Result<Option<KmsContext>, TransformError> {
    let entry = stored.get(CONTEXT).filter(|_| kind == SseKind::Kms);
    Ok(entry.map(context::parse).transpose()?.flatten())
}

fn without_sealed_key(stored: &Internal<'_>) -> Result<Option<EncryptionRecord>, TransformError> {
    let traces = [MULTIPART, IV, ALGORITHM, KEY_ID, DATA_KEY, CONTEXT];
    if traces.iter().any(|name| stored.get(name).is_some()) {
        return Err(TransformError::Damaged("no sealed key"));
    }
    Ok(None)
}

fn algorithm(stored: &Internal<'_>, kind: SseKind) -> Result<SealAlgorithm, TransformError> {
    let name = stored.get(ALGORITHM).ok_or(TransformError::Damaged("seal algorithm"))?;
    if name == CURRENT_SEAL.as_bytes() {
        return Ok(SealAlgorithm::DareHmacSha256);
    }
    if name != LEGACY_SEAL.as_bytes() {
        return Err(TransformError::Unsupported("seal algorithm"));
    }
    if kind != SseKind::Customer {
        return Err(TransformError::Unsupported("legacy seal algorithm"));
    }
    Ok(SealAlgorithm::LegacyDareSha256)
}

fn decoded(value: Option<&[u8]>, what: &'static str) -> Result<Vec<u8>, TransformError> {
    value
        .and_then(|text| STANDARD.decode(text).ok())
        .ok_or(TransformError::Damaged(what))
}

fn fixed<const N: usize>(value: Option<&[u8]>, what: &'static str) -> Result<[u8; N], TransformError> {
    decoded(value, what)?
        .try_into()
        .map_err(|_| TransformError::Damaged(what))
}

fn data_key(stored: &Internal<'_>) -> Result<Option<KmsDataKey>, TransformError> {
    let damaged = TransformError::Damaged("data key");
    match (stored.get(KEY_ID), stored.get(DATA_KEY)) {
        (None, None) => Ok(None),
        (Some(id), Some(sealed)) => Ok(Some(KmsDataKey {
            key_id: String::from_utf8(id.to_vec()).map_err(|_| damaged)?,
            ciphertext: decoded(Some(sealed), "data key")?,
        })),
        _ => Err(damaged),
    }
}

/// Refuses a record that no writer makes.
fn check(record: &EncryptionRecord) -> Result<(), TransformError> {
    if record.key.algorithm == SealAlgorithm::LegacyDareSha256 {
        return Err(TransformError::Invalid("legacy seal algorithm"));
    }
    if (record.kind == SseKind::Customer) == record.data_key.is_some() {
        return Err(TransformError::Invalid("data key"));
    }
    if record.context.is_some() && record.kind != SseKind::Kms {
        return Err(TransformError::Invalid("context"));
    }
    Ok(())
}

pub(crate) fn write(prefix: &str, record: &EncryptionRecord) -> Result<Entries, TransformError> {
    check(record)?;
    let sealed_name = match record.kind {
        SseKind::Customer => CUSTOMER_KEY,
        SseKind::Managed => MANAGED_KEY,
        SseKind::Kms => KMS_KEY,
    };
    let mut written = vec![
        entry(prefix, IV, &STANDARD.encode(record.key.iv)),
        entry(prefix, ALGORITHM, CURRENT_SEAL),
        entry(prefix, sealed_name, &STANDARD.encode(record.key.sealed)),
    ];
    if let Some(data_key) = &record.data_key {
        written.push(entry(prefix, KEY_ID, &data_key.key_id));
        written.push(entry(prefix, DATA_KEY, &STANDARD.encode(&data_key.ciphertext)));
    }
    if let Some(client) = record.context.as_ref().filter(|client| !KmsContext::is_empty(client)) {
        written.push(entry(prefix, CONTEXT, &STANDARD.encode(context::bytes(client))));
    }
    if record.multipart {
        written.push(entry(prefix, MULTIPART, ""));
    }
    Ok(written)
}
