//! KMS value types: Context canonical JSON, DEK text form, errors, the stub KMS, the public `Kms` trait.
use super::common::*;
use s3lite_crypto::internal::kms::{self, Context, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest, MACRequest};

fn marshal(pairs: &[(&str, &str)]) -> String {
    String::from_utf8(Context(meta(pairs)).marshal_text().unwrap()).unwrap()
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
    let dek = kms::DEK { key_id: "k".into(), version: 0, plaintext: vec![1, 2, 3], ciphertext: vec![9, 8, 7] };
    let text = String::from_utf8(dek.marshal_text().unwrap()).unwrap();
    assert_eq!(text, format!(r#"{{"keyid":"k","ciphertext":"{}"}}"#, b64(&[9, 8, 7])));
    let mut back = kms::DEK::default();
    back.unmarshal_text(text.as_bytes()).unwrap();
    assert_eq!((back.key_id.as_str(), back.ciphertext.clone(), back.plaintext.len()), ("k", vec![9, 8, 7], 0));
    let versioned = kms::DEK { version: 3, ..dek };
    assert!(String::from_utf8(versioned.marshal_text().unwrap()).unwrap().contains(r#""version":3"#));
    assert!(kms::DEK::default().unmarshal_text(b"nope").is_err());
}

#[test]
fn kms_errors_carry_http_status_api_code_and_cause() {
    assert_eq!((kms::ERR_PERMISSION.code, kms::ERR_KEY_NOT_FOUND.code, kms::ERR_KEY_EXISTS.code, kms::ERR_DECRYPT.code), (403, 404, 409, 400));
    assert_eq!(kms::ERR_NOT_SUPPORTED.code, 501);
    let e = kms::err_key_creation_failed("disk full");
    assert_eq!((e.code, e.api_code), (500, "kms:KeyCreationFailed"));
    assert!(e.error().contains("disk full") && e.to_string() == e.error());
    assert!(s3lite_errkit::has(&anyhow::Error::new(kms::ERR_KEY_NOT_FOUND), &kms::ERR_KEY_NOT_FOUND));
    assert!(!s3lite_errkit::has(&anyhow::Error::new(kms::ERR_KEY_NOT_FOUND), &kms::ERR_DECRYPT));
}

#[tokio::test]
async fn the_stub_kms_knows_the_keys_it_was_given() {
    let k = kms::new_stub("stub-key");
    assert_eq!(k.version().await.unwrap(), "stub");
    k.create_key(&CreateKeyRequest { name: "second".into() }).await.unwrap();
    let dup = k.create_key(&CreateKeyRequest { name: "second".into() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&dup), Some(&kms::ERR_KEY_EXISTS));
    let (keys, next) = k.list_keys(&mut ListRequest::default()).await.unwrap();
    assert_eq!((keys.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), next.as_str()), (vec!["stub-key", "second"], ""));
    assert_eq!(keys[0].created_by, kms::STUB_CREATED_BY);
}

#[tokio::test]
async fn the_stub_kms_returns_fixed_data_keys_and_echoes_decrypt_and_mac() {
    let k = kms::new_stub("stub-key");
    let d = k.generate_key(&mut GenerateKeyRequest::default()).await.unwrap();
    assert_eq!((d.key_id.as_str(), d.plaintext.len()), ("stub-key", 32));
    let missing = k.generate_key(&mut GenerateKeyRequest { name: "none".into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&missing), Some(&kms::ERR_KEY_NOT_FOUND));
    let plain = k.decrypt(&DecryptRequest { ciphertext: b"ct".to_vec(), ..Default::default() }).await.unwrap();
    assert_eq!(plain, b"ct");
    assert_eq!(k.mac(&mut MACRequest { message: b"m".to_vec(), ..Default::default() }).await.unwrap(), b"m");
    assert_eq!(k.ap_is().await.unwrap().len(), 1);
}

/// `kms::Kms` is the connection trait the KMS implementations satisfy; a downstream crate can implement it.
struct Fixed;

#[async_trait::async_trait]
impl kms::Kms for Fixed {
    async fn version(&self) -> anyhow::Result<String> {
        Ok("fixed".into())
    }
    async fn ap_is(&self) -> anyhow::Result<Vec<s3lite_admin_types::KMSAPI>> {
        Ok(Vec::new())
    }
    async fn status(&self) -> anyhow::Result<std::collections::HashMap<String, s3lite_admin_types::ItemState>> {
        Ok(Default::default())
    }
    async fn create_key(&self, _: &CreateKeyRequest) -> anyhow::Result<()> {
        Ok(())
    }
    async fn list_keys(&self, _: &ListRequest) -> anyhow::Result<(Vec<s3lite_admin_types::KMSKeyInfo>, String)> {
        Ok((Vec::new(), String::new()))
    }
    async fn generate_key(&self, r: &GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Ok(kms::DEK { key_id: r.name.clone(), plaintext: vec![1; 32], ciphertext: vec![2; 8], version: 0 })
    }
    async fn decrypt(&self, r: &DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Ok(r.ciphertext.clone())
    }
    async fn mac(&self, r: &MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(r.message.clone())
    }
}

#[tokio::test]
async fn a_custom_kms_implementation_plugs_into_the_kms_wrapper() {
    let k = kms::KMS {
        type_: kms::BUILTIN,
        default_key: "dflt".into(),
        conn: Box::new(Fixed),
        req_ok: Default::default(),
        req_err: Default::default(),
        req_fail: Default::default(),
        latency_buckets: vec![std::time::Duration::from_millis(10)],
        latency: vec![Default::default()],
    };
    let d = k.generate_key(&mut GenerateKeyRequest::default()).await.unwrap();
    assert_eq!(d.key_id, "dflt", "the default key is used when the request names none");
    assert_eq!(k.metrics().await.unwrap().req_ok, 1);
    assert_eq!(k.version().await.unwrap(), "fixed");
}
