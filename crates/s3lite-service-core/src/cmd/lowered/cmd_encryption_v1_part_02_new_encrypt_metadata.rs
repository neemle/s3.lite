//! Items lowered out of `cmd/encryption_v1/part_02_new_encrypt_metadata` so that the crates form a DAG (services split, phase A).

use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::object::ObjectRef;
use crate::cmd::ConfigState;
use std::sync::Arc;
use crate::cmd::EncryptionError;
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectPartInfo;
use anyhow::Result;
use crate::cmd::SSEDARE_PACKAGE_BLOCK_SIZE;
use crate::cmd::SSEDARE_PACKAGE_META_SIZE;
use s3lite_types::reloc::api_errors::TamperError;
use anyhow::anyhow;
use crate::cmd::hmac_sha256;
use crate::cmd::kind_is;
use crate::cmd::parse_sse_copy_customer_request;
use crate::cmd::parse_sse_customer_header;
use std::io::Read;
use tokio_util::sync::CancellationToken;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_sio as sio;
use s3lite_crypto::internal::crypto;
use s3lite_crypto::internal::kms;

/// What `newEncryptMetadataWith` seals a new object key for (one value instead of six arguments).
pub struct SealRequest<'a> {
    pub kind: Option<&'static dyn crypto::Type>,
    pub key_id: &'a str,
    pub key: &'a [u8],
    pub bucket: &'a str,
    pub object: &'a str,
    pub crypto_ctx: kms::Context,
}

pub(crate) async fn new_encrypt_metadata_with(config: &ConfigState, request: SealRequest<'_>, metadata: &mut HashMap<String, String>) -> Result<crypto::ObjectKey> {
    if kind_is(request.kind, &crypto::S3) {
        request.seal_with_default_kms_key(config, metadata).await
    } else if kind_is(request.kind, &crypto::S3KMS) {
        request.seal_with_named_kms_key(config, metadata).await
    } else if kind_is(request.kind, &crypto::SSEC) {
        Ok(request.seal_with_customer_key(metadata))
    } else {
        Err(anyhow!("encryption type '{}' not supported", request.kind.map_or_default(s3lite_crypto::internal::crypto::Type::string)))
    }
}

impl SealRequest<'_> {
    /// SSE-S3: the key comes from the default KMS key.
    pub(crate) async fn seal_with_default_kms_key(&self, config: &ConfigState, metadata: &mut HashMap<String, String>) -> Result<crypto::ObjectKey> {
        let kms = config.kms.as_ref().ok_or_else(|| anyhow::Error::new(EncryptionError::KMSNotConfigured))?;
        let generated = kms
            .generate_key(&mut kms::GenerateKeyRequest { associated_data: kms::Context::from([(self.bucket.to_string(), pathx::join(&[self.bucket, self.object]))]), ..Default::default() })
            .await?;

        let object_key = crypto::generate_key(&generated.plaintext, None);
        let sealed_key = object_key.seal(&generated.plaintext, crypto::generate_iv(None), &crypto::S3.string(), crypto::ObjectPath { bucket: self.bucket, object: self.object });
        *metadata = crypto::S3.create_metadata(Some(std::mem::take(metadata)), &generated.key_id, &generated.ciphertext, &sealed_key);
        Ok(object_key)
    }

    /// SSE-KMS: the key is the one the client names.
    pub(crate) async fn seal_with_named_kms_key(&self, config: &ConfigState, metadata: &mut HashMap<String, String>) -> Result<crypto::ObjectKey> {
        let kms = config.kms.as_ref().ok_or_else(|| anyhow::Error::new(EncryptionError::KMSNotConfigured))?;

        // If the context does not contain the bucket key
        // we must add it for key generation. However,
        // the context must be stored exactly like the
        // client provided it. Therefore, we create a copy
        // of the client provided context and add the bucket
        // key, if not present.
        let mut kms_ctx = kms::Context::default();
        kms_ctx.extend(self.crypto_ctx.iter().map(|(name, value)| (name.clone(), value.clone())));
        if !kms_ctx.contains_key(self.bucket) {
            kms_ctx.insert(self.bucket.to_string(), pathx::join(&[self.bucket, self.object]));
        }
        let generated = match kms.generate_key(&mut kms::GenerateKeyRequest { name: self.key_id.to_string(), associated_data: kms_ctx, ..Default::default() }).await {
            Ok(generated) => generated,
            Err(err) if s3lite_errkit::has(&err, &kms::ERR_KEY_NOT_FOUND) => return Err(anyhow::Error::new(EncryptionError::KMSKeyNotFound)),
            Err(err) => return Err(err),
        };

        let object_key = crypto::generate_key(&generated.plaintext, None);
        let sealed_key = object_key.seal(&generated.plaintext, crypto::generate_iv(None), &crypto::S3KMS.string(), crypto::ObjectPath { bucket: self.bucket, object: self.object });
        *metadata = crypto::S3KMS.create_metadata(Some(std::mem::take(metadata)), crypto::KmsDataKey { key_id: &generated.key_id, ciphertext: &generated.ciphertext }, &sealed_key, &self.crypto_ctx);
        Ok(object_key)
    }

    /// SSE-C: the key is the one the client provides.
    pub(crate) fn seal_with_customer_key(&self, metadata: &mut HashMap<String, String>) -> crypto::ObjectKey {
        let object_key = crypto::generate_key(self.key, None);
        let sealed_key = object_key.seal(self.key, crypto::generate_iv(None), &crypto::SSEC.string(), crypto::ObjectPath { bucket: self.bucket, object: self.object });
        *metadata = crypto::SSEC.create_metadata(Some(std::mem::take(metadata)), &sealed_key);
        object_key
    }
}

pub async fn new_encrypt_reader(cfg: &ConfigState, _ctx: &CancellationToken, content: Box<dyn Read + Send>, request: SealRequest<'_>, metadata: &mut HashMap<String, String>) -> Result<(Box<dyn Read + Send>, crypto::ObjectKey)> {
    let object_encryption_key = new_encrypt_metadata_with(cfg, request, metadata).await?;

    let Ok(reader) = sio::encrypt_reader(
        content,
        sio::Config {
            key: object_encryption_key.0[..].to_vec(),
            min_version: sio::VERSION20,
            ..Default::default()
        },
    ) else {
        return Err(anyhow::Error::new(crypto::SseError::InvalidCustomerKey));
    };

    Ok((reader, object_encryption_key))
}

pub async fn decrypt_object_meta_with(config: &ConfigState, key: &[u8], bucket: &str, object: &str, metadata: &HashMap<String, String>) -> Result<Vec<u8>> {
    let (kind, _) = crypto::is_encrypted(metadata);
    if kind_is(kind, &crypto::S3) {
        if config.kms.is_none() {
            return Err(anyhow::Error::new(EncryptionError::KMSNotConfigured));
        }
        let object_key = crypto::S3.unseal_object_key(config.kms.as_ref().as_deref(), metadata, bucket, object).await?;
        Ok(object_key.0[..].to_vec())
    } else if kind_is(kind, &crypto::S3KMS) {
        if config.kms.is_none() {
            return Err(anyhow::Error::new(EncryptionError::KMSNotConfigured));
        }
        let object_key = crypto::S3KMS.unseal_object_key(config.kms.as_ref().as_deref(), metadata, bucket, object).await?;
        Ok(object_key.0[..].to_vec())
    } else if kind_is(kind, &crypto::SSEC) {
        let sealed_key = crypto::SSEC.parse_metadata(metadata)?;
        let mut object_key = crypto::ObjectKey([0u8; 32]);
        object_key.unseal(key, &sealed_key, &crypto::SSEC.string(), crypto::ObjectPath { bucket, object })?;
        Ok(object_key.0[..].to_vec())
    } else {
        Err(anyhow::Error::new(TamperError::ObjectTampered))
    }
}

// DecryptRequestWithSequenceNumberR - same as
// DecryptRequestWithSequenceNumber but with a reader
pub(crate) async fn decrypt_request_with_sequence_number_r(config: &ConfigState, client: Box<dyn Read + Send>, headers: &::http::HeaderMap, source: &DecryptSource<'_>) -> Result<Box<dyn Read + Send>> {
    if crypto::SSEC.is_encrypted(source.metadata) {
        let key = parse_sse_customer_header(headers)?;
        return new_decrypt_reader(config, client, &key, source).await;
    }
    new_decrypt_reader(config, client, &[], source).await
}

/// The stored object whose stream is decrypted, with the sequence number the decryption starts at.
pub(crate) struct DecryptSource<'a> {
    pub object: ObjectRef<'a>,
    pub seq_number: u32,
    pub metadata: &'a HashMap<String, String>,
}

/// The part of a stored object whose blocks are decrypted.
pub(crate) struct BlocksRequest<'a> {
    pub seq_number: u32,
    pub part_start: usize,
    pub object_info: &'a ObjectInfo,
    pub copy_source: bool,
}

// DecryptCopyRequestR - same as DecryptCopyRequest, but with a
// Reader
pub(crate) async fn decrypt_copy_request_r(config: &ConfigState, client: Box<dyn Read + Send>, headers: &::http::HeaderMap, source: &DecryptSource<'_>) -> Result<Box<dyn Read + Send>> {
    let mut key: Vec<u8> = Vec::new();
    if crypto::SSE_COPY.is_requested(headers) {
        key = parse_sse_copy_customer_request(headers, source.metadata)?;
    }
    new_decrypt_reader(config, client, &key, source).await
}

// checkSSECReadKey authenticates a supplied SSE-C read key against the sealed
// object key when a read has no data from which to build a decryptor.
pub(crate) fn check_ssec_read_key(headers: &::http::HeaderMap, oi: &ObjectInfo, options: &ObjectOptions) -> Result<()> {
    if options.no_decryption || options.transition.restore_request.is_some() || !crypto::SSEC.is_encrypted(&oi.user_defined) {
        return Ok(());
    }
    if crypto::SSE_COPY.is_requested(headers) {
        crypto::SSE_COPY.unseal_object_key(headers, &oi.user_defined, &oi.bucket, &oi.name)?;
        Ok(())
    } else if crypto::SSEC.is_requested(headers) {
        crypto::SSEC.unseal_object_key(headers, &oi.user_defined, &oi.bucket, &oi.name)?;
        Ok(())
    } else {
        Ok(())
    }
}

pub(crate) async fn new_decrypt_reader(config: &ConfigState, client: Box<dyn Read + Send>, key: &[u8], source: &DecryptSource<'_>) -> Result<Box<dyn Read + Send>> {
    let object_encryption_key = decrypt_object_meta_with(config, key, source.object.bucket, source.object.object, source.metadata).await?;
    new_decrypt_reader_with_object_key(client, &object_encryption_key, source.seq_number)
}

pub(crate) fn new_decrypt_reader_with_object_key(client: Box<dyn Read + Send>, object_encryption_key: &[u8], seq_number: u32) -> Result<Box<dyn Read + Send>> {
    match sio::decrypt_reader(client, sio::Config { key: object_encryption_key.to_vec(), sequence_number: seq_number, ..Default::default() }) {
        Ok(reader) => Ok(reader),
        Err(_) => Err(anyhow::Error::new(crypto::SseError::InvalidCustomerKey)),
    }
}

// DecryptBlocksRequestR - same as DecryptBlocksRequest but with a
// reader
pub(crate) async fn decrypt_blocks_request_r(config: &ConfigState, input_reader: Box<dyn Read + Send>, headers: &::http::HeaderMap, request: BlocksRequest<'_>) -> Result<Box<dyn Read + Send>> {
    let BlocksRequest { seq_number, part_start, object_info: oi, copy_source } = request;
    // Single part case
    if !oi.is_multipart() {
        let source = DecryptSource { object: ObjectRef::new(&oi.bucket, &oi.name), seq_number, metadata: &oi.user_defined };
        if copy_source {
            return decrypt_copy_request_r(config, input_reader, headers, &source).await;
        }
        return decrypt_request_with_sequence_number_r(config, input_reader, headers, &source).await;
    }

    let ssec_client_key = source_client_key(headers, oi, copy_source)?;
    // Decrypt the OEK once and reuse it for all subsequent parts.
    let object_encryption_key = decrypt_object_meta_with(config, &ssec_client_key, &oi.bucket, &oi.name, &oi.user_defined).await?;
    let mut reader = DecryptBlocksReader::new(input_reader, seq_number, part_start, oi.parts.clone(), object_encryption_key);
    let count = reader.parts[reader.part_index].number;
    reader.build_decrypter(count as i32)?;
    Ok(Box::new(reader))
}

/// In case of SSE-C, we have to decrypt the OEK using the client-provided key.
/// In case of a SSE-C server-side copy, the client might provide two keys,
/// one for the source and one for the target. This reader is the source.
pub(crate) fn source_client_key(headers: &::http::HeaderMap, object_info: &ObjectInfo, copy_source: bool) -> Result<Vec<u8>> {
    if !crypto::SSEC.is_encrypted(&object_info.user_defined) {
        return Ok(Vec::new());
    }
    let key = if copy_source && crypto::SSE_COPY.is_requested(headers) { crypto::SSE_COPY.parse_http(headers)? } else { crypto::SSEC.parse_http(headers)? };
    Ok(key[..].to_vec())
}

// helper for the Go pattern of wrapping one io.Reader repeatedly (io.LimitReader(d.reader, n))
pub(crate) struct SharedReader(pub Arc<parking_lot::Mutex<Box<dyn Read + Send>>>);

impl Read for SharedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

// DecryptBlocksReader - decrypts multipart parts, while implementing
// a io.Reader compatible interface.
pub(crate) struct DecryptBlocksReader {
    // Source of the encrypted content that will be decrypted
    pub reader: Arc<parking_lot::Mutex<Box<dyn Read + Send>>>,
    // Current decrypter for the current encrypted data block
    pub decrypter: Option<Box<dyn Read + Send>>,
    // Start sequence number
    pub start_seq_num: u32,
    // Current part index
    pub part_index: usize,
    // Parts information
    pub parts: Vec<ObjectPartInfo>,

    pub object_encryption_key: Vec<u8>,
    pub part_dec_rel_offset: i64,
    pub part_enc_rel_offset: i64,
}

impl DecryptBlocksReader {
    /// A reader that starts at the DARE package `seq_number` of the part `part_index` of the encrypted stream.
    pub fn new(reader: Box<dyn Read + Send>, seq_number: u32, part_index: usize, parts: Vec<ObjectPartInfo>, object_encryption_key: Vec<u8>) -> Self {
        Self {
            reader: Arc::new(parking_lot::Mutex::new(reader)),
            decrypter: None,
            start_seq_num: seq_number,
            part_index,
            parts,
            object_encryption_key,
            part_dec_rel_offset: seq_number as i64 * SSEDARE_PACKAGE_BLOCK_SIZE,
            part_enc_rel_offset: seq_number as i64 * (SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE),
        }
    }

    pub(crate) fn build_decrypter(&mut self, part_id: i32) -> Result<()> {
        let part_i_dbin: [u8; 4] = (part_id as u32).to_le_bytes(); // marshal part ID

        // derive part encryption key from part ID and object key
        let part_encryption_key = hmac_sha256(&self.object_encryption_key, &part_i_dbin[..]);

        // Limit the reader, so the decryptor doesn't receive bytes
        // from the next part (different DARE stream)
        let enc_len_to_read = self.parts[self.part_index].size - self.part_enc_rel_offset;
        let limited: Box<dyn Read + Send> = Box::new(SharedReader(self.reader.clone()).take(enc_len_to_read as u64));
        let decrypter = new_decrypt_reader_with_object_key(limited, &part_encryption_key, self.start_seq_num)?;

        self.decrypter = Some(decrypter);
        Ok(())
    }

    /// Reads from the current part, which holds more than the buffer.
    pub(crate) fn read_in_part(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.decrypter.as_mut().unwrap().read(buffer)?;
        if count == 0 && !buffer.is_empty() {
            return Ok(0); // io.EOF
        }
        self.part_dec_rel_offset += count as i64;
        Ok(count)
    }

    /// Reads the rest of the current part and goes on in the next one.
    pub(crate) fn read_to_part_end(&mut self, buffer: &mut [u8], unread_len: usize) -> std::io::Result<usize> {
        self.decrypter.as_mut().unwrap().read_exact(&mut buffer[..unread_len])?;

        // We should now proceed to next part, reset all
        // values appropriately.
        self.part_enc_rel_offset = 0;
        self.part_dec_rel_offset = 0;
        self.start_seq_num = 0;

        self.part_index += 1;
        if self.part_index == self.parts.len() {
            return Ok(unread_len); // Go: return n1, io.EOF
        }

        let count = self.parts[self.part_index].number;
        self.build_decrypter(count as i32).map_err(|err| std::io::Error::new(std::io::ErrorKind::Other, err.to_string()))?;

        let next_len = self.decrypter.as_mut().unwrap().read(&mut buffer[unread_len..])?;
        if next_len == 0 && !buffer[unread_len..].is_empty() {
            return Ok(unread_len); // io.EOF of the next part right away: hand out what we have
        }

        self.part_dec_rel_offset += next_len as i64;
        Ok(unread_len + next_len)
    }
}

impl Read for DecryptBlocksReader {
    // Go returns len(p) because sio's DecryptReader always fills p; the Rust sio reader may return short reads
    // (e.g. at a DARE package boundary), so report the number of bytes actually produced.
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.part_index >= self.parts.len() {
            // (Go would index out of range; after EOF has been returned we keep returning EOF)
            return Ok(0);
        }
        let dec_part_size = sio::decrypted_size(self.parts[self.part_index].size as u64).unwrap_or_default();
        let unread_part_len = dec_part_size as i64 - self.part_dec_rel_offset;
        if (buffer.len() as i64) < unread_part_len {
            return self.read_in_part(buffer);
        }
        self.read_to_part_end(buffer, unread_part_len as usize)
    }
}
