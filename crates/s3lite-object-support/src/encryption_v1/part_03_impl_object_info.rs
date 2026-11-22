use std::sync::Arc;
use s3lite_service_core::cmd::EncryptionError;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use s3lite_service_core::cmd::ReqHead;
use s3lite_types::domain::types::RequestError;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::SSEDARE_PACKAGE_BLOCK_SIZE;
use s3lite_service_core::cmd::SSEDARE_PACKAGE_META_SIZE;
use s3lite_types::reloc::api_errors::TamperError;
use anyhow::anyhow;
use s3lite_service_core::cmd::get_decrypted_e_tag;
use s3lite_service_core::cmd::is_replica_trusted;
use s3lite_ctx::Ctx;
use s3lite_sio;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use crate::internal::logger;

// DecryptETag decrypts the ETag that is part of given object
// with the given object encryption key.
//
// However, DecryptETag does not try to decrypt the ETag if
// it consists of a 128 bit hex value (32 hex chars) and exactly
// one '-' followed by a 32-bit number.
// This special case addresses randomly-generated ETags generated
// by the s3.lite server when running in non-compat mode. These
// random ETags are not encrypt.
//
// Calling DecryptETag with a non-randomly generated ETag will
// fail.
pub fn decrypt_e_tag(key: &crypto::ObjectKey, object: &ObjectInfo) -> Result<String> {
    let n = object.e_tag.matches('-').count();
    if n > 0 {
        if n != 1 {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        let i = object.e_tag.find('-').unwrap();
        if object.e_tag[..i].len() != 32 {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        if hex::decode(&object.e_tag[..32]).is_err() {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        if object.e_tag[i + 1..].parse::<i32>().is_err() {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        return Ok(object.e_tag.clone());
    }

    let etag = hex::decode(&object.e_tag)?;
    let etag = key.unseal_e_tag(&etag)?;
    Ok(hex::encode(etag))
}



/// Where the requested range of a decrypted object lies in the encrypted stream.
#[derive(Default)]
struct EncryptedRange {
    enc_off: i64,
    enc_length: i64,
    skip_len: i64,
    seq_number: u32,
    part_start: usize,
}

/// The sum of the sizes of the parts before the current one, as plain and as encrypted.
#[derive(Default)]
struct PartCursor {
    plain: i64,
    encrypted: i64,
}

impl PartCursor {
    fn skip(&mut self, plain_size: i64) {
        self.plain += plain_size;
        self.encrypted += sio::encrypted_size(plain_size as u64).unwrap_or_default() as i64;
    }

    /// The index of the part, from `first` on, that holds the offset; the cursor ends at the start of it.
    /// (The offset is validated, so it lies in the last part when no earlier one holds it.)
    fn find_part(&mut self, sizes: &[i64], first: usize, offset: i64) -> usize {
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
fn locate_encrypted_range(sizes: &[i64], off: i64, length: i64) -> EncryptedRange {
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
fn decrypted_part_sizes(info: &ObjectInfo) -> Result<Vec<i64>> {
    let tampered = |_| anyhow::Error::new(TamperError::ObjectTampered);
    if !info.is_multipart() {
        return Ok(vec![sio::decrypted_size(info.size as u64).map_err(tampered)? as i64]);
    }
    info.parts.iter().map(|part| sio::decrypted_size(part.size as u64).map(|size| size as i64).map_err(tampered)).collect()
}

fn encrypted_range(info: &ObjectInfo, rs: Option<&HTTPRangeSpec>) -> Result<EncryptedRange> {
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

// DecryptObjectInfo tries to decrypt the provided object if it is encrypted.
// It fails if the object is encrypted and the HTTP headers don't contain
// SSE-C headers or the object is not encrypted but SSE-C headers are provided. (AWS behavior)
// DecryptObjectInfo returns 'ErrNone' if the object is not encrypted or the
// decryption succeeded.
//
// DecryptObjectInfo also returns whether the object is encrypted or not.
pub async fn decrypt_object_info(env: (&ConfigState, &Ctx), info: &mut ObjectInfo, request_head: Option<&ReqHead>) -> (bool, Option<Error>) {
    let (config, ctx) = env;
    // Directories are never encrypted.
    if info.is_dir {
        return (false, None);
    }
    let Some(request_head) = request_head else {
        return (false, Some(anyhow::Error::new(RequestError::InvalidArgument)));
    };
    let (_, encrypted) = crypto::is_encrypted(&info.user_defined);
    if let Some(error) = invalid_sse_parameters(request_head, encrypted) {
        return (false, Some(error));
    }
    if !encrypted {
        return (false, None);
    }
    if let Some(error) = refused_encrypted_request(info, request_head, ctx) {
        return (true, Some(error));
    }
    let (_, error) = info.decrypted_size();
    if let Some(error) = error {
        return (true, Some(error));
    }
    if !crypto::is_multi_part(&info.user_defined) {
        info.e_tag = get_decrypted_e_tag(config, &request_head.headers, &info.clone(), false).await;
    }
    (true, None)
}

/// The error of a request with SSE parameters that cannot apply to the object.
fn invalid_sse_parameters(request_head: &ReqHead, encrypted: bool) -> Option<Error> {
    let headers = &request_head.headers;
    let invalid = || Some(anyhow::Error::new(EncryptionError::InvalidEncryptionParameters));
    // disallow X-Amz-Server-Side-Encryption header on HEAD and GET
    if (request_head.method == ::http::Method::GET || request_head.method == ::http::Method::HEAD)
        && (crypto::S3.is_requested(headers) || crypto::S3KMS.is_requested(headers)) {
        return invalid();
    }
    if !encrypted && crypto::SSEC.is_requested(headers) && xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE).is_empty() {
        return invalid();
    }
    None
}

/// The error of a request that does not carry the keys to read an encrypted object.
fn refused_encrypted_request(info: &ObjectInfo, request_head: &ReqHead, ctx: &Ctx) -> Option<Error> {
    let headers = &request_head.headers;
    let metadata = &info.user_defined;
    let ssec_requested = crypto::SSEC.is_requested(headers) || crypto::SSE_COPY.is_requested(headers);
    let is_copy = !xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE).is_empty();
    let server_sealed = crypto::S3.is_encrypted(metadata) || crypto::S3KMS.is_encrypted(metadata);
    let refused = (crypto::SSEC.is_encrypted(metadata) && !ssec_requested && !is_replica_trusted(ctx)) || (server_sealed && !is_copy && ssec_requested);
    refused.then(|| anyhow::Error::new(EncryptionError::EncryptedObject))
}

// (async because decryptObjectMeta needs the KMS)
pub type ObjectMetaDecryptFn = Arc<dyn Fn(String, Vec<u8>) -> futures::future::BoxFuture<'static, Result<Vec<u8>>> + Send + Sync>;

pub use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;
