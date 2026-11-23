use crate::cmd::*;
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use s3lite_crypto::internal::crypto;
use crate::cmd::encryption_v1::decrypt_sse::decrypt_sealed_meta_with;

/// Decrypts the sealed metadata `input` of the object with the key of the client; empty input stays empty.
pub(super) async fn decrypt_meta(config: HostPorts<'static>, object_info: &ObjectInfo, headers: &::http::HeaderMap, (base_key, input): (&str, Vec<u8>)) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Ok(input);
    }
    let key = client_key_of(headers)?;
    decrypt_sealed_meta_with(config, object_info, &key, base_key, &input).await
}

/// The key the client sent for the object: the copy source key, else the SSE-C key (none when it cannot be parsed).
fn client_key_of(headers: &::http::HeaderMap) -> Result<Vec<u8>> {
    if crypto::SSE_COPY.is_requested(headers) {
        return Ok(crypto::SSE_COPY.parse_http(headers)?[..].to_vec());
    }
    Ok(crypto::SSEC.parse_http(headers).map(|key| key[..].to_vec()).unwrap_or_default())
}
