use super::headers_key::{config, info_of, no_headers, sealing_key};
use crate::cmd::{ObjectInfoCompressionIndex, metadata_encrypter};
use s3lite_crypto::internal::crypto;
use std::collections::HashMap;

#[tokio::test]
async fn an_encrypted_compression_index_round_trips_and_reports_damaged_ciphertext() {
    let host = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(host, &crypto::S3, &mut metadata).await;
    let encrypt = metadata_encrypter(key);
    let object = info_of(metadata, &[]);
    let raw = b"compression-block-index";
    let mut sealed = encrypt("compression-index", raw);
    assert_ne!(sealed, raw);
    assert_eq!(
        object
            .compression_index_decrypt(host, &sealed, &no_headers())
            .await
            .unwrap(),
        raw
    );

    sealed.pop();
    assert!(
        object
            .compression_index_decrypt(host, &sealed, &no_headers())
            .await
            .is_err()
    );
}
