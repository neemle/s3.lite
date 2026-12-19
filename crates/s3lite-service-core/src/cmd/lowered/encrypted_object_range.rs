//! Items lowered out of `cmd/encryption_v1/part_03_impl_object_info` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_crypto::internal::crypto::Type;
use std::sync::Arc;
use anyhow::Error;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use crate::cmd::lowered::stored_transform::stored_transform;
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::SecretKey;
use s3lite_types::reloc::api_errors::TamperError;
use anyhow::anyhow;
use crate::cmd::decrypt_object_meta_with;
use crate::cmd::hmac_sha256;
use s3lite_sio as sio;
use s3lite_crypto::internal::crypto;
use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;

// For encrypted objects, the ETag sent by client if available
// is stored in encrypted form in the backend. Decrypt the ETag
// if ETag was previously encrypted.
pub async fn get_decrypted_e_tag(config: HostPorts<'_>, headers: &::http::HeaderMap, obj_info: &ObjectInfo, copy_source: bool) -> String {
    let mut key: [u8; 32] = [0u8; 32];
    // If ETag is contentMD5Sum return it as is.
    if obj_info.e_tag.len() == 32 {
        return obj_info.e_tag.clone();
    }

    if crypto::is_multi_part(&obj_info.user_defined) {
        return obj_info.e_tag.clone();
    }

    if crypto::SSE_COPY.is_requested(headers) {
        match crypto::SSE_COPY.parse_http(headers) {
            Ok(k) => key = k,
            Err(_) => return obj_info.e_tag.clone(),
        }
    }

    // As per AWS S3 Spec, ETag for SSE-C encrypted objects need not be MD5Sum of the data.
    // Since server side copy with same source and dest just replaces the ETag, we save
    // encrypted content MD5Sum as ETag for both SSE-C and SSE-KMS, we standardize the ETag
    // encryption across SSE-C and SSE-KMS, and only return last 32 bytes for SSE-C
    if (crypto::SSEC.is_encrypted(&obj_info.user_defined) || crypto::S3KMS.is_encrypted(&obj_info.user_defined)) && !copy_source {
        return try_decrypt_e_tag(&[], &obj_info.e_tag, false);
    }

    let Ok(object_encryption_key) =
        decrypt_object_meta_with(config, &key[..], &obj_info.bucket, &obj_info.name, &obj_info.user_defined).await
    else {
        return obj_info.e_tag.clone();
    };
    try_decrypt_e_tag(&object_encryption_key, &obj_info.e_tag, true)
}

// helper to decrypt Etag given object encryption key and encrypted ETag
// An SSE-S3 value that cannot be opened (no hex text, not sealed with this key) is shown as stored, a short hex text in
// lower case; its forms are the transformation's. The ETag of an SSE-C or SSE-KMS object is the last 32 characters of the
// stored text whatever the text is: a replica may keep a source ETag such as `<md5>-3` there, and a client holds the
// ETag it was shown before, so that cut is the one the original server makes and the transformation does not model.
pub fn try_decrypt_e_tag(key: &[u8], encrypted_e_tag: &str, is_sses3: bool) -> String {
    if !is_sses3 {
        return encrypted_e_tag_suffix(encrypted_e_tag).to_owned();
    }
    // A key that is not 32 bytes long is cut or padded with zeros, as it always was: such a value is then shown by the
    // same rules, an unsealed hex text in lower case.
    let mut object_key = SecretKey(<[u8; 32]>::default());
    let used = key.len().min(32);
    object_key.0[..used].copy_from_slice(&key[..used]);
    stored_transform().managed_etag(&object_key, encrypted_e_tag)
}

fn encrypted_e_tag_suffix(etag: &str) -> &str {
    etag.get(etag.len().saturating_sub(32)..).unwrap_or(etag)
}

/// Where the requested range of a decrypted object lies in the encrypted stream.
#[derive(Default)]
pub struct EncryptedRange {
    pub enc_off: i64,
    pub enc_length: i64,
    pub skip_len: i64,
    pub seq_number: u32,
    pub part_start: usize,
}

/// The stored size of each part (of the object for a single part object).
fn stored_part_sizes(info: &ObjectInfo) -> Vec<i64> {
    if info.is_multipart() { info.parts.iter().map(|part| part.size).collect() } else { vec![info.size] }
}

/// The decrypted size of each part (of the object for a single part object).
pub fn decrypted_part_sizes(info: &ObjectInfo) -> Result<Vec<i64>> {
    let tampered = || anyhow::Error::new(TamperError::ObjectTampered);
    stored_part_sizes(info)
        .into_iter()
        .map(|size| {
            let stored = u64::try_from(size).map_err(|_| tampered())?;
            let plain = stored_transform().decrypted_size(stored).map_err(|_| tampered())?;
            // (a plain size is smaller than the stored size it came from, which was an i64)
            Ok(plain as i64)
        })
        .collect()
}

pub fn encrypted_range(info: &ObjectInfo, rs: Option<&HTTPRangeSpec>) -> Result<EncryptedRange> {
    let (_, ok) = crypto::is_encrypted(&info.user_defined);
    if !ok {
        return Err(anyhow!("Object is not encrypted"));
    }
    let Some(rs) = rs else {
        // No range, so offsets refer to the whole object.
        return Ok(EncryptedRange { enc_length: info.size, ..Default::default() });
    };
    // The decrypted part sizes (single element for single part object) and the total decrypted object size. The stored
    // sizes are the ones the plain sizes were made of: none is negative (the plain sizes were made of them) and their
    // total, which is not smaller than the plain total, is checked to fit in an i64; so do the plain total and every
    // offset, length and size of the plan below, which none is larger than the stored total.
    let sizes = decrypted_part_sizes(info)?;
    let stored: Vec<u64> = stored_part_sizes(info).into_iter().map(|size| size as u64).collect();
    stored.iter().try_fold(0i64, |total, size| total.checked_add(*size as i64)).ok_or(TamperError::ObjectTampered)?;
    let (off, length) = Some(rs.clone()).get_offset_length(sizes.iter().sum())?;
    // A range that starts before the object is refused; one that is empty or turned round is refused by the plan.
    let start = u64::try_from(off).map_err(|_| anyhow!("the range starts at {off}, before the object"))?;
    let end = (off + length) as u64;
    let signed = |size: u64| size as i64;
    let plan = stored_transform().plan_encrypted_read(&stored, start..end)?;
    Ok(EncryptedRange {
        enc_off: signed(plan.stored_offset),
        enc_length: signed(plan.stored_length),
        skip_len: signed(plan.skip_stream),
        seq_number: plan.sequence,
        part_start: plan.first_part,
    })
}

pub trait ObjectInfoEncRange {
    fn get_decrypted_range(&self, rs: Option<&HTTPRangeSpec>) -> (i64, i64, i64, u32, usize, Option<Error>);
    fn encrypted_size(&self) -> i64;
}

impl ObjectInfoEncRange for ObjectInfo {
    // GetDecryptedRange - To decrypt the range (off, length) of the
    // decrypted object stream, we need to read the range (encOff,
    // encLength) of the encrypted object stream to decrypt it, and
    // compute skipLen, the number of bytes to skip in the beginning of
    // the encrypted range.
    //
    // In addition we also compute the object part number for where the
    // requested range starts, along with the DARE sequence number within
    // that part. For single part objects, the partStart will be 0.
    // Returns (encOff, encLength, skipLen, seqNumber, partStart, err)
    fn get_decrypted_range(&self, rs: Option<&HTTPRangeSpec>) -> (i64, i64, i64, u32, usize, Option<Error>) {
        match encrypted_range(self, rs) {
            Ok(range) => (range.enc_off, range.enc_length, range.skip_len, range.seq_number, range.part_start, None),
            Err(error) => (0, 0, 0, 0, 0, Some(error)),
        }
    }

    // EncryptedSize returns the size of the object after encryption.
    // An encrypted object is always larger than a plain object
    // except for zero size objects.
    fn encrypted_size(&self) -> i64 {
        // The size of a part is 5 TB at most with AWS S3, and the sio maximum is 256 TB: the size always fits.
        sio::encrypted_size(self.size as u64).unwrap_or_default() as i64
    }
}

// (async because decryptObjectMeta needs the KMS)
pub type ObjectMetaDecryptFn = Arc<dyn Fn(String, Vec<u8>) -> futures::future::BoxFuture<'static, Result<Vec<u8>>> + Send + Sync>;

// metadataEncrypter returns a function that will read data from input,
// encrypt it using the provided key and return the result.
// 0 sized inputs are passed through.
pub fn metadata_encrypter(key: crypto::ObjectKey) -> ObjectMetaEncryptFn {
    Arc::new(move |base_key: &str, data: &[u8]| -> Vec<u8> {
        if data.is_empty() {
            return data.to_vec();
        }
        let mut buffer: Vec<u8> = Vec::new();
        let mac_sum = hmac_sha256(&key.0[..], base_key.as_bytes());
        // (the key is 32 bytes long, the source and the sink are memory: nothing fails)
        let _ = sio::encrypt(&mut buffer, &mut std::io::Cursor::new(data), sio::Config { key: mac_sum, ..Default::default() });
        buffer
    })
}
