use s3lite_sio as sio;
use crate::cmd::{
    EncryptionError, HostPorts, kind_is, parse_sse_copy_customer_request, parse_sse_customer_header,
};
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::object::ObjectRef;
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::{Result, anyhow};
use s3lite_types::reloc::api_errors::TamperError;
use std::io::Read;
use tokio_util::sync::CancellationToken;
use s3lite_crypto::internal::crypto;
use crate::cmd::lowered::cmd_encryption_v1_new_encrypt_metadata::seal_request::SealRequest;
use crate::cmd::lowered::cmd_encryption_v1_new_encrypt_metadata::decrypt_source::DecryptSource;
use crate::cmd::lowered::cmd_encryption_v1_new_encrypt_metadata::blocks_request::BlocksRequest;
use crate::cmd::lowered::cmd_encryption_v1_new_encrypt_metadata::decrypt_blocks_reader::DecryptBlocksReader;

pub async fn new_encrypt_metadata_with(config: HostPorts<'_>, request: SealRequest<'_>, metadata: &mut HashMap<String, String>) -> Result<crypto::ObjectKey> {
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

pub async fn new_encrypt_reader(cfg: HostPorts<'_>, _ctx: &CancellationToken, content: Box<dyn Read + Send>, request: SealRequest<'_>, metadata: &mut HashMap<String, String>) -> Result<(Box<dyn Read + Send>, crypto::ObjectKey)> {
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

pub async fn decrypt_object_meta_with(config: HostPorts<'_>, key: &[u8], bucket: &str, object: &str, metadata: &HashMap<String, String>) -> Result<Vec<u8>> {
    let (kind, _) = crypto::is_encrypted(metadata);
    if kind_is(kind, &crypto::S3) {
        if config.kms.kms().is_none() {
            return Err(anyhow::Error::new(EncryptionError::KMSNotConfigured));
        }
        let object_key = crypto::S3.unseal_object_key(config.kms.kms().as_deref(), metadata, bucket, object).await?;
        Ok(object_key.0[..].to_vec())
    } else if kind_is(kind, &crypto::S3KMS) {
        if config.kms.kms().is_none() {
            return Err(anyhow::Error::new(EncryptionError::KMSNotConfigured));
        }
        let object_key = crypto::S3KMS.unseal_object_key(config.kms.kms().as_deref(), metadata, bucket, object).await?;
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
pub async fn decrypt_request_with_sequence_number_r(config: HostPorts<'_>, client: Box<dyn Read + Send>, headers: &::http::HeaderMap, source: &DecryptSource<'_>) -> Result<Box<dyn Read + Send>> {
    if crypto::SSEC.is_encrypted(source.metadata) {
        let key = parse_sse_customer_header(headers)?;
        return new_decrypt_reader(config, client, &key, source).await;
    }
    new_decrypt_reader(config, client, &[], source).await
}

// DecryptCopyRequestR - same as DecryptCopyRequest, but with a
// Reader
pub async fn decrypt_copy_request_r(config: HostPorts<'_>, client: Box<dyn Read + Send>, headers: &::http::HeaderMap, source: &DecryptSource<'_>) -> Result<Box<dyn Read + Send>> {
    let mut key: Vec<u8> = Vec::new();
    if crypto::SSE_COPY.is_requested(headers) {
        key = parse_sse_copy_customer_request(headers, source.metadata)?;
    }
    new_decrypt_reader(config, client, &key, source).await
}

// checkSSECReadKey authenticates a supplied SSE-C read key against the sealed
// object key when a read has no data from which to build a decryptor.
pub fn check_ssec_read_key(headers: &::http::HeaderMap, oi: &ObjectInfo, options: &ObjectOptions) -> Result<()> {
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

pub async fn new_decrypt_reader(config: HostPorts<'_>, client: Box<dyn Read + Send>, key: &[u8], source: &DecryptSource<'_>) -> Result<Box<dyn Read + Send>> {
    let object_encryption_key = decrypt_object_meta_with(config, key, source.object.bucket, source.object.object, source.metadata).await?;
    new_decrypt_reader_with_object_key(client, &object_encryption_key, source.seq_number)
}

pub fn new_decrypt_reader_with_object_key(client: Box<dyn Read + Send>, object_encryption_key: &[u8], seq_number: u32) -> Result<Box<dyn Read + Send>> {
    match sio::decrypt_reader(client, sio::Config { key: object_encryption_key.to_vec(), sequence_number: seq_number, ..Default::default() }) {
        Ok(reader) => Ok(reader),
        Err(_) => Err(anyhow::Error::new(crypto::SseError::InvalidCustomerKey)),
    }
}

// DecryptBlocksRequestR - same as DecryptBlocksRequest but with a
// reader
pub async fn decrypt_blocks_request_r(config: HostPorts<'_>, input_reader: Box<dyn Read + Send>, headers: &::http::HeaderMap, request: BlocksRequest<'_>) -> Result<Box<dyn Read + Send>> {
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
pub fn source_client_key(headers: &::http::HeaderMap, object_info: &ObjectInfo, copy_source: bool) -> Result<Vec<u8>> {
    if !crypto::SSEC.is_encrypted(&object_info.user_defined) {
        return Ok(Vec::new());
    }
    let key = if copy_source && crypto::SSE_COPY.is_requested(headers) { crypto::SSE_COPY.parse_http(headers)? } else { crypto::SSEC.parse_http(headers)? };
    Ok(key[..].to_vec())
}
