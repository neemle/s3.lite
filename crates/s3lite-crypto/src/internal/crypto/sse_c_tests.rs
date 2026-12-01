//! SSE-C: the client key comes from the request, the sealed key from the metadata, and both must match.
use super::*;
use crate::internal::crypto::key::ObjectPath;
use crate::internal::http as xhttp;
use md5::Digest as _;
use crate::sio;

fn b64(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn headers(pairs: &[(&'static str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(*name, http::HeaderValue::from_str(value).expect("a visible ASCII header value"));
    }
    map
}

fn client_key_headers(key: [u8; 32]) -> http::HeaderMap {
    headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &b64(key)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &b64(md5::Md5::digest(key))),
    ])
}

fn sealed_under(ext_key: [u8; 32], bucket: &str, object: &str) -> (ObjectKey, SealedKey) {
    let object_key = ObjectKey([9u8; 32]);
    let sealed = object_key.seal(&ext_key, [2u8; 32], "SSE-C", ObjectPath { bucket, object });
    (object_key, sealed)
}

#[test]
fn sse_c_is_asked_for_by_its_headers_and_seen_in_its_metadata_entry() {
    assert_eq!(SSEC.string(), "SSE-C");
    assert!(!SSEC.is_requested(&headers(&[])));
    assert!(SSEC.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, "a-md5")])));

    assert!(!SSEC.is_encrypted(&HashMap::new()));
    let (_, sealed) = sealed_under([7u8; 32], "bucket", "object");
    let metadata = SSEC.create_metadata(None, &sealed);
    assert!(SSEC.is_encrypted(&metadata));
}

#[test]
fn sse_c_metadata_carries_the_iv_the_algorithm_and_the_sealed_key() {
    let (_, sealed) = sealed_under([7u8; 32], "bucket", "object");

    let metadata = SSEC.create_metadata(None, &sealed);
    assert_eq!(metadata.len(), 3);
    assert_eq!(metadata[META_ALGORITHM], SEAL_ALGORITHM, "SSE-C always writes the current algorithm");
    assert_eq!(metadata[META_IV], b64(sealed.iv));
    assert_eq!(metadata[META_SEALED_KEY_SSEC], b64(sealed.key));

    let mut stored = HashMap::new();
    stored.insert("Content-Type".to_string(), "application/octet-stream".to_string());
    let metadata = SSEC.create_metadata(Some(stored), &sealed);
    assert_eq!(metadata.len(), 4, "the caller's entries stay next to the SSE-C entries");
    assert_eq!(metadata["Content-Type"], "application/octet-stream");
}

#[test]
fn sse_c_never_writes_the_legacy_seal_algorithm() {
    let sealed = SealedKey { key: [0u8; 64], iv: [0u8; 32], algorithm: INSECURE_SEAL_ALGORITHM.to_string() };
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SSEC.create_metadata(None, &sealed))).err().expect("the critical call panics");
    assert!(payload.downcast_ref::<logger::ErrCriticalT>().is_some(), "the panic payload is ErrCritical");
}

#[test]
fn sse_c_reads_a_stored_key_under_both_seal_algorithms() {
    let client_key = [7u8; 32];
    let (object_key, sealed) = sealed_under(client_key, "bucket", "object");
    let metadata = SSEC.create_metadata(None, &sealed);
    let read = SSEC.parse_metadata(&metadata).expect("the metadata just written");
    assert_eq!(read.key, sealed.key);
    assert_eq!(read.iv, sealed.iv);
    assert_eq!(read.algorithm, SEAL_ALGORITHM);

    // An object uploaded long ago carries the DARE 1.0 package and the legacy algorithm name.
    let mut sha = sha2::Sha256::new();
    sha.update(client_key);
    sha.update([2u8; 32]);
    let mut package: Vec<u8> = Vec::new();
    let mut source = std::io::Cursor::new(object_key.0.to_vec());
    sio::encrypt(&mut package, &mut source, sio::Config { key: sha.finalize().to_vec(), ..Default::default() }).expect("one 64 byte package");
    let mut legacy = HashMap::new();
    legacy.insert(META_ALGORITHM.to_string(), INSECURE_SEAL_ALGORITHM.to_string());
    legacy.insert(META_IV.to_string(), b64([2u8; 32]));
    legacy.insert(META_SEALED_KEY_SSEC.to_string(), b64(&package));
    let read = SSEC.parse_metadata(&legacy).expect("a legacy object is still readable");
    assert_eq!(read.algorithm, INSECURE_SEAL_ALGORITHM);
    let unsealed = unseal_stored_object_key(&client_key[..], &legacy, "bucket", "object").expect("the legacy key under the same client key");
    assert_eq!(unsealed.0, object_key.0);
}

#[test]
fn sse_c_metadata_is_refused_when_a_part_is_missing_or_malformed() {
    let (_, sealed) = sealed_under([7u8; 32], "bucket", "object");
    let complete = SSEC.create_metadata(None, &sealed);

    let error = SSEC.parse_metadata(&HashMap::new()).err().expect("no metadata");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalIV);

    let mut only_iv = HashMap::new();
    only_iv.insert(META_IV.to_string(), b64(sealed.iv));
    let error = SSEC.parse_metadata(&only_iv).err().expect("an IV alone");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalSealAlgorithm);

    let mut iv_and_algorithm = only_iv.clone();
    iv_and_algorithm.insert(META_ALGORITHM.to_string(), SEAL_ALGORITHM.to_string());
    let error = SSEC.parse_metadata(&iv_and_algorithm).err().expect("no sealed key");
    assert_eq!(error.to_string(), "The object metadata is missing the internal sealed key for SSE-C");

    let mut unknown_algorithm = complete.clone();
    unknown_algorithm.insert(META_ALGORITHM.to_string(), "DAREv3-HMAC-SHA256".to_string());
    let error = SSEC.parse_metadata(&unknown_algorithm).err().expect("an unknown algorithm");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidInternalSealAlgorithm);

    let mut short_key = complete.clone();
    short_key.insert(META_SEALED_KEY_SSEC.to_string(), b64([0u8; 64 - 1]));
    let error = SSEC.parse_metadata(&short_key).err().expect("a truncated sealed key");
    assert_eq!(error.to_string(), "The internal sealed key for SSE-C is invalid");
}

#[test]
fn unsealing_uses_the_client_key_of_the_request() {
    let client_key = [7u8; 32];
    let (object_key, sealed) = sealed_under(client_key, "bucket", "object");
    let metadata = SSEC.create_metadata(None, &sealed);

    assert_eq!(SSEC.parse_http(&client_key_headers(client_key)).expect("a valid SSE-C request"), client_key);
    assert_eq!(SSEC.unseal_object_key(&client_key_headers(client_key), &metadata, "bucket", "object").expect("the matching client key").0, object_key.0);

    let error = SSEC.unseal_object_key(&headers(&[]), &metadata, "bucket", "object").err().expect("no SSE-C header");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidCustomerAlgorithm, "the headers are parsed before the metadata");
}
