//! The fake KMS of the testkit: it answers like the static-key KMS and fails the calls whose switch is on.
#![cfg(feature = "services-server")]
use s3lite_services::internal::kms::{CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest, MACRequest};
use s3lite_testkit::kms_faults::{faulty_kms, KmsFaults};
use std::sync::atomic::AtomicBool;

#[tokio::test]
async fn a_call_fails_while_its_switch_is_on_and_every_call_answers_otherwise() {
    let (kms, faults) = faulty_kms("faulty-key").unwrap();
    assert_eq!(kms.version().await.unwrap(), "v1");
    assert!(kms.ap_is().await.is_err(), "the static-key KMS lists no APIs");
    assert!(kms.status().await.is_ok());
    assert!(kms.create_key(&CreateKeyRequest { name: "other".to_string() }).await.is_err(), "the static-key KMS creates no keys");
    assert!(kms.list_keys(&mut ListRequest::default()).await.is_ok());
    let key = kms.generate_key(&mut GenerateKeyRequest::default()).await.unwrap();
    let opened = kms.decrypt(&DecryptRequest { name: key.key_id.clone(), version: key.version, ciphertext: key.ciphertext.clone(), ..Default::default() }).await.unwrap();
    assert_eq!(opened, key.plaintext);
    let mut mac = MACRequest { name: key.key_id.clone(), message: b"message".to_vec(), ..Default::default() };
    assert!(kms.mac(&mut mac).await.is_ok());

    let switches: [(&AtomicBool, &str); 4] = [(&faults.generate_key, "generate_key"), (&faults.decrypt, "decrypt"), (&faults.mac, "mac"), (&faults.status, "status")];
    for (switch, name) in switches {
        KmsFaults::set(switch, true);
        let failed = match name {
            "generate_key" => kms.generate_key(&mut GenerateKeyRequest::default()).await.is_err(),
            "decrypt" => kms.decrypt(&DecryptRequest { name: key.key_id.clone(), version: key.version, ciphertext: key.ciphertext.clone(), ..Default::default() }).await.is_err(),
            "mac" => kms.mac(&mut mac).await.is_err(),
            _ => kms.status().await.is_err(),
        };
        assert!(failed, "{name} fails while its switch is on");
        KmsFaults::set(switch, false);
    }
    assert!(kms.generate_key(&mut GenerateKeyRequest::default()).await.is_ok(), "the switches are off again");
}
