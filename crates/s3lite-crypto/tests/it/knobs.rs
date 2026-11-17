//! Environment knobs and the exported TLS cipher lists.
use super::common::*;
use s3lite_crypto::internal::crypto;
use s3lite_tlskit::CipherSuite as suite;
use s3lite_tlskit as tls;

#[test]
fn auto_encryption_follows_the_bool_variable() {
    for (value, want) in [("on", true), ("true", true), ("1", true), ("off", false), ("0", false), ("maybe", false)] {
        let _env = env_with(&[("S3LITE_KMS_AUTO_ENCRYPTION", value)]);
        assert_eq!(crypto::LookupAutoEncryption(), want, "{value}");
    }
    let _env = env_with(&[]);
    assert!(!crypto::LookupAutoEncryption(), "off by default");
    assert_eq!(crypto::EnvKMSAutoEncryption, "S3LITE_KMS_AUTO_ENCRYPTION");
}

#[test]
fn key_ids_are_replicated_unless_switched_off() {
    assert!(s3lite_crypto::internal::kms::ReplicateKeyID());
    assert_eq!(s3lite_crypto::internal::kms::EnvKMSReplicateKeyID, "S3LITE_KMS_REPLICATE_KEYID");
}

#[test]
fn dare_ciphers_are_aes_gcm_and_chacha() {
    assert_eq!(crypto::DARECiphers(), vec![s3lite_sio::AES_GCM, s3lite_sio::CHACHA20_POLY1305]);
}

#[test]
fn tls_cipher_lists_are_the_tlskit_ones_and_modern_first() {
    assert_eq!(crypto::TLSCiphers(), tls::TLSCiphers());
    assert_eq!(crypto::TLSCiphersBackwardCompatible(), tls::TLSCiphersBackwardCompatible());
    let modern = crypto::TLSCiphers();
    assert_eq!(modern.len(), 9);
    assert_eq!(&modern[..3], &[
        u16::from(suite::TLS13_CHACHA20_POLY1305_SHA256),
        u16::from(suite::TLS13_AES_128_GCM_SHA256),
        u16::from(suite::TLS13_AES_256_GCM_SHA384)
    ]);
    assert!(!modern.contains(&u16::from(suite::TLS_RSA_WITH_AES_128_CBC_SHA)), "no CBC and no RSA key exchange in the strict list");
    let compat = crypto::TLSCiphersBackwardCompatible();
    assert_eq!(compat.len(), 17);
    assert!(modern.iter().all(|c| compat.contains(c)), "the compatible list extends the strict one");
    assert!(compat.contains(&u16::from(suite::TLS_RSA_WITH_AES_256_CBC_SHA)));
}
