//! The ETag forms of an encrypted object as the translated code worked them out: the oracle of the differential tests.

use s3lite_crypto::internal::crypto;

pub(super) fn suffix(etag: &str) -> &str {
    etag.get(etag.len().saturating_sub(32)..).unwrap_or(etag)
}

pub(super) fn try_decrypt_e_tag(key: &[u8], encrypted_e_tag: &str, is_sses3: bool) -> String {
    if !is_sses3 {
        return suffix(encrypted_e_tag).to_owned();
    }
    let mut object_key = crypto::ObjectKey(<[u8; 32]>::default());
    let n = std::cmp::min(32, key.len());
    object_key.0[..n].copy_from_slice(&key[..n]);
    let Ok(enc_bytes) = hex::decode(encrypted_e_tag) else {
        return encrypted_e_tag.to_string();
    };
    let Ok(etag_bytes) = object_key.unseal_e_tag(&enc_bytes) else {
        return encrypted_e_tag.to_string();
    };
    hex::encode(etag_bytes)
}
