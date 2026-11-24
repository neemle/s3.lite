//! KMS value types: Context canonical JSON, DEK text form, errors, the public `Kms` trait.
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
    let encoded = marshal(&[("x", "1"), ("y", "2"), ("z", "3")]);
    let other_encoded = marshal(&[("z", "3"), ("x", "1"), ("y", "2")]);
    assert_eq!(encoded, other_encoded);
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
    let test_err_key_creation_failed = kms::err_key_creation_failed("disk full");
    assert_eq!((test_err_key_creation_failed.code, test_err_key_creation_failed.api_code), (500, "kms:KeyCreationFailed"));
    assert!(test_err_key_creation_failed.error().contains("disk full") && test_err_key_creation_failed.to_string() == test_err_key_creation_failed.error());
    assert!(s3lite_errkit::has(&anyhow::Error::new(kms::ERR_KEY_NOT_FOUND), &kms::ERR_KEY_NOT_FOUND));
    assert!(!s3lite_errkit::has(&anyhow::Error::new(kms::ERR_KEY_NOT_FOUND), &kms::ERR_DECRYPT));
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
    async fn generate_key(&self, generate_key_request: &GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Ok(kms::DEK { key_id: generate_key_request.name.clone(), plaintext: vec![1; 32], ciphertext: vec![2; 8], version: 0 })
    }
    async fn decrypt(&self, decrypt_request: &DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Ok(decrypt_request.ciphertext.clone())
    }
    async fn mac(&self, mac_request: &MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(mac_request.message.clone())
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
    let generate_key = k.generate_key(&mut GenerateKeyRequest::default()).await.unwrap();
    assert_eq!(generate_key.key_id, "dflt", "the default key is used when the request names none");
    assert_eq!(k.metrics().await.unwrap().req_ok, 1);
    assert_eq!(k.version().await.unwrap(), "fixed");
}

#[test]
fn context_json_escapes_control_and_separator_characters_and_keeps_other_unicode() {
    assert_eq!(marshal(&[("k", "a\rb")]), r#"{"k":"a\rb"}"#);
    assert_eq!(marshal(&[("k", "\u{2029}x\u{2028}")]), r#"{"k":"\u2029x\u2028"}"#);
    assert_eq!(marshal(&[("é€", "ü\u{FFFD}😀")]), "{\"é€\":\"ü\u{FFFD}😀\"}");
}

#[test]
fn a_context_is_built_from_a_map_or_an_array_of_pairs() {
    let from_map = Context::from(meta(&[("a", "1")]));
    let from_pairs = Context::from([("a".to_string(), "1".to_string())]);
    assert_eq!(from_map, from_pairs);
    assert_eq!(from_map.get("a").map(String::as_str), Some("1"));
}

#[test]
fn dek_text_form_reads_missing_members_as_empty_and_refuses_bad_base64() {
    let mut dek = kms::DEK { plaintext: vec![1], ..Default::default() };
    dek.unmarshal_text(br#"{"keyid":"k","version":2,"ciphertext":null}"#).unwrap();
    assert_eq!((dek.key_id.as_str(), dek.version, dek.ciphertext.len(), dek.plaintext.len()), ("k", 2, 0, 0));
    dek.unmarshal_text(b"{}").unwrap();
    assert_eq!((dek.key_id.as_str(), dek.version, dek.ciphertext.len()), ("", 0, 0));
    assert!(kms::DEK::default().unmarshal_text(br#"{"ciphertext":"%%%"}"#).is_err());
    assert!(kms::DEK::default().unmarshal_text(br#"{"ciphertext":5}"#).is_err(), "the ciphertext is a string");
}

#[test]
fn error_matches_compares_the_text_of_every_error_in_the_chain() {
    let error = anyhow::Error::new(std::io::Error::other("disk full")).context("while sealing");
    assert!(kms::error_matches(&error, &"while sealing"));
    assert!(kms::error_matches(&error, &"disk full"));
    assert!(!kms::error_matches(&error, &"disk"));
    assert!(kms::error_matches(&anyhow::Error::new(kms::ERR_KEY_EXISTS), &kms::ERR_KEY_EXISTS));
}

#[test]
fn the_kms_type_names_are_the_display_names_of_the_implementations() {
    assert_eq!((kms::MIN_KES.string().as_str(), kms::BUILTIN.string().as_str()), ("s3.lite KES", "s3.lite builtin"));
    assert_ne!(kms::MIN_KES, kms::BUILTIN);
}

/// A connection whose data key requests fail with an error that is not a `kms::Error`.
struct Unclassified;

#[async_trait::async_trait]
impl kms::Kms for Unclassified {
    async fn version(&self) -> anyhow::Result<String> {
        Ok(String::new())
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
    async fn generate_key(&self, _: &GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Err(anyhow::anyhow!("socket closed"))
    }
    async fn decrypt(&self, _: &DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::Error::new(kms::err_key_creation_failed("server error")))
    }
    async fn mac(&self, _: &MACRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::Error::new(kms::ERR_KEY_NOT_FOUND))
    }
}

#[tokio::test]
async fn metrics_count_server_errors_as_failures_and_everything_else_as_defined_errors() {
    let k = kms::KMS {
        type_: kms::BUILTIN,
        default_key: "dflt".into(),
        conn: Box::new(Unclassified),
        req_ok: Default::default(),
        req_err: Default::default(),
        req_fail: Default::default(),
        latency_buckets: vec![std::time::Duration::from_millis(10)],
        latency: vec![Default::default()],
    };
    assert!(k.generate_key(&mut GenerateKeyRequest::default()).await.is_err(), "an error of no known kind");
    assert!(k.decrypt(&DecryptRequest::default()).await.is_err(), "a server error (500)");
    assert!(k.mac(&mut MACRequest::default()).await.is_err(), "a defined error (404)");
    let metrics = k.metrics().await.unwrap();
    assert_eq!((metrics.req_ok, metrics.req_err, metrics.req_fail), (0, 2, 1));
}

#[test]
fn metrics_keep_the_latency_bounds_as_nanosecond_strings() {
    use std::time::Duration;
    let mut metrics = kms::Metrics { req_ok: 3, ..Default::default() };
    metrics.latency.insert(Duration::from_millis(5), 2);
    let text = serde_json::to_string(&metrics).unwrap();
    assert!(text.contains(r#""kms_resp_time":{"5000000":2}"#), "{text}");
    let back: kms::Metrics = serde_json::from_str(&text).unwrap();
    assert_eq!((back.req_ok, back.latency.get(&Duration::from_millis(5))), (3, Some(&2)));
    let bound = r#"{"kms_req_success":0,"kms_req_error":0,"kms_req_failure":0,"kms_resp_time":{"soon":1}}"#;
    assert!(serde_json::from_str::<kms::Metrics>(bound).is_err(), "a bound that is no number of nanoseconds");
    let shape = r#"{"kms_req_success":0,"kms_req_error":0,"kms_req_failure":0,"kms_resp_time":[1]}"#;
    assert!(serde_json::from_str::<kms::Metrics>(shape).is_err(), "a histogram that is no map");
}
