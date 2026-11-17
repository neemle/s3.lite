//! KMS value types: Context canonical JSON, DEK text form, errors, the stub KMS, the public `Kms` trait.
use super::common::*;
use s3lite_crypto::internal::kms::{self, Context, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest, MACRequest};

fn marshal(pairs: &[(&str, &str)]) -> String {
    String::from_utf8(Context(meta(pairs)).MarshalText().unwrap()).unwrap()
}

#[test]
fn context_json_is_canonical_sorted_and_escaped() {
    assert_eq!(marshal(&[]), "{}");
    assert_eq!(marshal(&[("a", "b")]), r#"{"a":"b"}"#);
    assert_eq!(marshal(&[("b", "2"), ("a", "1"), ("c", "3")]), r#"{"a":"1","b":"2","c":"3"}"#);
    assert_eq!(marshal(&[("k", "q\"\\/\n\t")]), r#"{"k":"q\"\\/\n\t"}"#);
    assert_eq!(marshal(&[("k", "<&>")]), r#"{"k":"\u003c\u0026\u003e"}"#);
    assert_eq!(marshal(&[("k", "\u{1}\u{2028}")]), r#"{"k":"\u0001\u2028"}"#);
}

#[test]
fn context_canonical_form_is_independent_of_insertion_order() {
    let a = marshal(&[("x", "1"), ("y", "2"), ("z", "3")]);
    let b = marshal(&[("z", "3"), ("x", "1"), ("y", "2")]);
    assert_eq!(a, b);
}

#[test]
fn dek_text_form_keeps_key_id_and_ciphertext_only() {
    let dek = kms::DEK { KeyID: "k".into(), Version: 0, Plaintext: vec![1, 2, 3], Ciphertext: vec![9, 8, 7] };
    let text = String::from_utf8(dek.MarshalText().unwrap()).unwrap();
    assert_eq!(text, format!(r#"{{"keyid":"k","ciphertext":"{}"}}"#, b64(&[9, 8, 7])));
    let mut back = kms::DEK::default();
    back.UnmarshalText(text.as_bytes()).unwrap();
    assert_eq!((back.KeyID.as_str(), back.Ciphertext.clone(), back.Plaintext.len()), ("k", vec![9, 8, 7], 0));
    let versioned = kms::DEK { Version: 3, ..dek };
    assert!(String::from_utf8(versioned.MarshalText().unwrap()).unwrap().contains(r#""version":3"#));
    assert!(kms::DEK::default().UnmarshalText(b"nope").is_err());
}

#[test]
fn kms_errors_carry_http_status_api_code_and_cause() {
    assert_eq!((kms::ErrPermission.Code, kms::ErrKeyNotFound.Code, kms::ErrKeyExists.Code, kms::ErrDecrypt.Code), (403, 404, 409, 400));
    assert_eq!(kms::ErrNotSupported.Code, 501);
    let e = kms::errKeyCreationFailed("disk full");
    assert_eq!((e.Code, e.APICode), (500, "kms:KeyCreationFailed"));
    assert!(e.Error().contains("disk full") && e.to_string() == e.Error());
    assert!(s3lite_errkit::has(&anyhow::Error::new(kms::ErrKeyNotFound), &kms::ErrKeyNotFound));
    assert!(!s3lite_errkit::has(&anyhow::Error::new(kms::ErrKeyNotFound), &kms::ErrDecrypt));
}

#[tokio::test]
async fn the_stub_kms_knows_the_keys_it_was_given() {
    let k = kms::NewStub("stub-key");
    assert_eq!(k.Version().await.unwrap(), "stub");
    k.CreateKey(&CreateKeyRequest { Name: "second".into() }).await.unwrap();
    let dup = k.CreateKey(&CreateKeyRequest { Name: "second".into() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&dup), Some(&kms::ErrKeyExists));
    let (keys, next) = k.ListKeys(&mut ListRequest::default()).await.unwrap();
    assert_eq!((keys.iter().map(|i| i.Name.as_str()).collect::<Vec<_>>(), next.as_str()), (vec!["stub-key", "second"], ""));
    assert_eq!(keys[0].CreatedBy, kms::StubCreatedBy);
}

#[tokio::test]
async fn the_stub_kms_returns_fixed_data_keys_and_echoes_decrypt_and_mac() {
    let k = kms::NewStub("stub-key");
    let d = k.GenerateKey(&mut GenerateKeyRequest::default()).await.unwrap();
    assert_eq!((d.KeyID.as_str(), d.Plaintext.len()), ("stub-key", 32));
    let missing = k.GenerateKey(&mut GenerateKeyRequest { Name: "none".into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&missing), Some(&kms::ErrKeyNotFound));
    let plain = k.Decrypt(&DecryptRequest { Ciphertext: b"ct".to_vec(), ..Default::default() }).await.unwrap();
    assert_eq!(plain, b"ct");
    assert_eq!(k.MAC(&mut MACRequest { Message: b"m".to_vec(), ..Default::default() }).await.unwrap(), b"m");
    assert_eq!(k.APIs().await.unwrap().len(), 1);
}

/// `kms::Kms` is the connection trait the KMS implementations satisfy; a downstream crate can implement it.
struct Fixed;

#[async_trait::async_trait]
impl kms::Kms for Fixed {
    async fn Version(&self) -> anyhow::Result<String> {
        Ok("fixed".into())
    }
    async fn APIs(&self) -> anyhow::Result<Vec<s3lite_admin_types::KMSAPI>> {
        Ok(Vec::new())
    }
    async fn Status(&self) -> anyhow::Result<std::collections::HashMap<String, s3lite_admin_types::ItemState>> {
        Ok(Default::default())
    }
    async fn CreateKey(&self, _: &CreateKeyRequest) -> anyhow::Result<()> {
        Ok(())
    }
    async fn ListKeys(&self, _: &ListRequest) -> anyhow::Result<(Vec<s3lite_admin_types::KMSKeyInfo>, String)> {
        Ok((Vec::new(), String::new()))
    }
    async fn GenerateKey(&self, r: &GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Ok(kms::DEK { KeyID: r.Name.clone(), Plaintext: vec![1; 32], Ciphertext: vec![2; 8], Version: 0 })
    }
    async fn Decrypt(&self, r: &DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Ok(r.Ciphertext.clone())
    }
    async fn MAC(&self, r: &MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(r.Message.clone())
    }
}

#[tokio::test]
async fn a_custom_kms_implementation_plugs_into_the_kms_wrapper() {
    let k = kms::KMS {
        Type: kms::Builtin,
        DefaultKey: "dflt".into(),
        conn: Box::new(Fixed),
        reqOK: Default::default(),
        reqErr: Default::default(),
        reqFail: Default::default(),
        latencyBuckets: vec![std::time::Duration::from_millis(10)],
        latency: vec![Default::default()],
    };
    let d = k.GenerateKey(&mut GenerateKeyRequest::default()).await.unwrap();
    assert_eq!(d.KeyID, "dflt", "the default key is used when the request names none");
    assert_eq!(k.Metrics().await.unwrap().ReqOK, 1);
    assert_eq!(k.Version().await.unwrap(), "fixed");
}
