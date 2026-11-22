//! Items lowered out of `cmd/encryption_v1/part_03_impl_object_info` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_crypto::internal::crypto::Type;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::cmd::ConfigState;
use std::sync::Arc;
use anyhow::Error;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use crate::cmd::SSEDARE_PACKAGE_BLOCK_SIZE;
use crate::cmd::SSEDARE_PACKAGE_META_SIZE;
use s3lite_types::reloc::api_errors::TamperError;
use anyhow::anyhow;
use crate::cmd::decrypt_object_meta_with;
use crate::cmd::hmac_sha256;
use s3lite_ctx::Ctx;
use s3lite_sio as sio;
use s3lite_crypto::internal::crypto;
use crate::internal::logger;
use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;

// For encrypted objects, the ETag sent by client if available
// is stored in encrypted form in the backend. Decrypt the ETag
// if ETag was previously encrypted.
pub async fn get_decrypted_e_tag(config: &ConfigState, headers: &::http::HeaderMap, obj_info: &ObjectInfo, copy_source: bool) -> String {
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
        return obj_info.e_tag[obj_info.e_tag.len().saturating_sub(32)..].to_string();
    }

    let Ok(object_encryption_key) =
        decrypt_object_meta_with(config, &key[..], &obj_info.bucket, &obj_info.name, &obj_info.user_defined).await
    else {
        return obj_info.e_tag.clone();
    };
    try_decrypt_e_tag(&object_encryption_key, &obj_info.e_tag, true)
}

// helper to decrypt Etag given object encryption key and encrypted ETag
pub fn try_decrypt_e_tag(key: &[u8], encrypted_e_tag: &str, is_sses3: bool) -> String {
    // ETag for SSE-C or SSE-KMS encrypted objects need not be content MD5Sum.While encrypted
    // md5sum is stored internally, return just the last 32 bytes of hex-encoded and
    // encrypted md5sum string for SSE-C
    if !is_sses3 {
        return encrypted_e_tag[encrypted_e_tag.len() - 32..].to_string();
    }
    let mut object_key = crypto::ObjectKey([0u8; 32]);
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

/// Where the requested range of a decrypted object lies in the encrypted stream.
#[derive(Default)]
pub(crate) struct EncryptedRange {
    pub enc_off: i64,
    pub enc_length: i64,
    pub skip_len: i64,
    pub seq_number: u32,
    pub part_start: usize,
}

/// The sum of the sizes of the parts before the current one, as plain and as encrypted.
#[derive(Default)]
pub(crate) struct PartCursor {
    pub plain: i64,
    pub encrypted: i64,
}

impl PartCursor {
    pub(crate) fn skip(&mut self, plain_size: i64) {
        self.plain += plain_size;
        self.encrypted += sio::encrypted_size(plain_size as u64).unwrap_or_default() as i64;
    }

    /// The index of the part, from `first` on, that holds the offset; the cursor ends at the start of it.
    /// (The offset is validated, so it lies in the last part when no earlier one holds it.)
    pub(crate) fn find_part(&mut self, sizes: &[i64], first: usize, offset: i64) -> usize {
        let last = sizes.len().saturating_sub(1);
        for (index, size) in sizes.iter().copied().enumerate().take(last).skip(first) {
            if offset < self.plain + size {
                return index;
            }
            self.skip(size);
        }
        last
    }
}

/// The range (decrypted offset, length) of an object of the part sizes in the encrypted stream.
pub(crate) fn locate_encrypted_range(sizes: &[i64], off: i64, length: i64) -> EncryptedRange {
    // Locate the part containing the start of the required range
    let mut cursor = PartCursor::default();
    let part_start = cursor.find_part(sizes, 0, off);

    let sse_dare_enc_package_block_size: i64 = SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE;
    let start_pkg_num = (off - cursor.plain) / SSEDARE_PACKAGE_BLOCK_SIZE;
    // Now we can calculate the number of bytes to skip
    let skip_len = (off - cursor.plain) % SSEDARE_PACKAGE_BLOCK_SIZE;
    let enc_off = cursor.encrypted + start_pkg_num * sse_dare_enc_package_block_size;

    // Locate the part containing the end of the required range
    let end_offset = off + length - 1;
    let part_end = cursor.find_part(sizes, part_start, end_offset);
    let end_pkg_num = (end_offset - cursor.plain) / SSEDARE_PACKAGE_BLOCK_SIZE;
    // Compute endEncOffset with one additional DARE package (so
    // we read the package containing the last desired byte).
    // Check if the DARE package containing the end offset is a
    // full sized package (as the last package in the part may be
    // smaller)
    let last_part_size = sio::encrypted_size(sizes[part_end] as u64).unwrap_or_default() as i64;
    let end_enc_offset = std::cmp::min(cursor.encrypted + (end_pkg_num + 1) * sse_dare_enc_package_block_size, cursor.encrypted + last_part_size);
    // Set the sequence number as the starting package number of the requested block
    EncryptedRange { enc_off, enc_length: end_enc_offset - enc_off, skip_len, seq_number: start_pkg_num as u32, part_start }
}

/// The decrypted size of each part (of the object for a single part object).
pub(crate) fn decrypted_part_sizes(info: &ObjectInfo) -> Result<Vec<i64>> {
    let tampered = |_| anyhow::Error::new(TamperError::ObjectTampered);
    if !info.is_multipart() {
        return Ok(vec![sio::decrypted_size(info.size as u64).map_err(tampered)? as i64]);
    }
    info.parts.iter().map(|part| sio::decrypted_size(part.size as u64).map(|size| size as i64).map_err(tampered)).collect()
}

pub(crate) fn encrypted_range(info: &ObjectInfo, rs: Option<&HTTPRangeSpec>) -> Result<EncryptedRange> {
    let (_, ok) = crypto::is_encrypted(&info.user_defined);
    if !ok {
        return Err(anyhow!("Object is not encrypted"));
    }
    let Some(rs) = rs else {
        // No range, so offsets refer to the whole object.
        return Ok(EncryptedRange { enc_length: info.size, ..Default::default() });
    };
    // The decrypted part sizes (single element for single part object) and the total decrypted object size.
    let sizes = decrypted_part_sizes(info)?;
    let (off, length) = Some(rs.clone()).get_offset_length(sizes.iter().sum())?;
    Ok(locate_encrypted_range(&sizes, off, length))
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
        let (size, error) = match sio::encrypted_size(self.size as u64) {
            Ok(size) => (size, None),
            Err(err) => (0u64, Some(err)),
        };
        if let Some(error) = error {
            // This cannot happen since AWS S3 allows parts to be 5GB at most
            // sio max. size is 256 TB
            let req_info = logger::ReqInfo::default();
            req_info.append_tags("size", &size.to_string());
            let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info);
            logger::critical_if(&ctx, Some(error), &[]);
        }
        size as i64
    }
}

// (async because decryptObjectMeta needs the KMS)
pub(crate) type ObjectMetaDecryptFn = Arc<dyn Fn(String, Vec<u8>) -> futures::future::BoxFuture<'static, Result<Vec<u8>>> + Send + Sync>;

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
        if sio::encrypt(&mut buffer, &mut std::io::Cursor::new(data), sio::Config { key: mac_sum, ..Default::default() }).is_err() {
            logger::critical_if(&Ctx::default(), Some(anyhow!("unable to encrypt using object key")), &[]);
        }
        buffer
    })
}
