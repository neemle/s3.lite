//! KMS configuration from the environment: which KMS is present, errors for incomplete or conflicting settings,
//! and `Connect` against an in-process KES.
use super::common::*;
use super::kes::{api_key, start_mock};
use s3lite_crypto::internal::kms::{self, Context, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest};
use tokio_util::sync::CancellationToken;

const SECRET: &str = "S3LITE_KMS_SECRET_KEY";
const SECRET_FILE: &str = "S3LITE_KMS_SECRET_KEY_FILE";

fn secret_value() -> String {
    format!("my-key:{}", b64(&[7u8; 32]))
}

fn present(pairs: &[(&str, &str)]) -> Result<bool, String> {
    let _env = env_with(pairs);
    kms::IsPresent().map_err(|e| text(&e))
}

#[test]
fn nothing_configured_means_no_kms() {
    assert_eq!(present(&[]), Ok(false));
    assert_eq!(present(&[(SECRET, "")]), Ok(false), "an empty static key counts as absent");
    assert_eq!(present(&[(SECRET_FILE, "/definitely/not/there")]), Ok(false), "a missing key file counts as absent");
}

#[test]
fn a_complete_configuration_of_each_kind_is_present() {
    assert_eq!(present(&[(SECRET, "k:v")]), Ok(true));
    let kms = [("S3LITE_KMS_SERVER", "https://kms"), ("S3LITE_KMS_ENCLAVE", "e"), ("S3LITE_KMS_SSE_KEY", "k"), ("S3LITE_KMS_API_KEY", "a")];
    assert_eq!(present(&kms), Ok(true));
    let kes = [("S3LITE_KMS_KES_ENDPOINT", "https://kes"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_API_KEY", "a")];
    assert_eq!(present(&kes), Ok(true));
    let mtls = [("S3LITE_KMS_KES_ENDPOINT", "https://kes"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_CERT_FILE", "c"), ("S3LITE_KMS_KES_KEY_FILE", "k")];
    assert_eq!(present(&mtls), Ok(true));
}

#[test]
fn conflicting_configurations_are_errors() {
    let both = [("S3LITE_KMS_SERVER", "s"), ("S3LITE_KMS_KES_ENDPOINT", "e")];
    assert!(present(&both).unwrap_err().contains("both KMS and KES"));
    let kms_static = [("S3LITE_KMS_SERVER", "s"), (SECRET, "k:v")];
    assert!(present(&kms_static).unwrap_err().contains("both KMS and static-key"));
    let kes_static = [("S3LITE_KMS_KES_ENDPOINT", "e"), (SECRET, "k:v")];
    assert!(present(&kes_static).unwrap_err().contains("both KES and static-key"));
    let file = temp_file("both", "x");
    let two = [(SECRET, "k:v"), (SECRET_FILE, file.to_str().unwrap())];
    let err = present(&two).unwrap_err();
    std::fs::remove_file(&file).unwrap();
    assert!(err.contains("invalid configuration for static KMS key"), "{err}");
}

#[test]
fn incomplete_configurations_name_the_missing_variable() {
    let cases: [(&[(&str, &str)], &str); 6] = [
        (&[("S3LITE_KMS_SERVER", "s")], "missing 'S3LITE_KMS_ENCLAVE'"),
        (&[("S3LITE_KMS_ENCLAVE", "e")], "missing 'S3LITE_KMS_SERVER'"),
        (&[("S3LITE_KMS_KES_KEY_NAME", "k")], "missing 'S3LITE_KMS_KES_ENDPOINT'"),
        (&[("S3LITE_KMS_KES_ENDPOINT", "e")], "missing 'S3LITE_KMS_KES_KEY_NAME'"),
        (&[("S3LITE_KMS_KES_ENDPOINT", "e"), ("S3LITE_KMS_KES_KEY_NAME", "k")], "missing authentication method"),
        (&[("S3LITE_KMS_KES_ENDPOINT", "e"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_CERT_FILE", "c")], "missing 'S3LITE_KMS_KES_KEY_FILE'"),
    ];
    for (pairs, want) in cases {
        let got = present(pairs).unwrap_err();
        assert!(got.contains(want), "{pairs:?}: wanted `{want}` in `{got}`");
    }
    let api_and_cert = [("S3LITE_KMS_KES_ENDPOINT", "e"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_API_KEY", "a"), ("S3LITE_KMS_KES_CERT_FILE", "c")];
    assert!(present(&api_and_cert).unwrap_err().contains("client certificate are both present"));
}

#[test]
fn endpoint_lists_expand_ellipses_and_skip_blanks() {
    assert_eq!(kms::expandEndpoints("https://a:1, ,https://b:2,").unwrap(), vec!["https://a:1", "https://b:2"]);
    let got = kms::expandEndpoints("https://kms-{1...3}.example.com:7373").unwrap();
    assert_eq!(got, vec!["https://kms-1.example.com:7373", "https://kms-2.example.com:7373", "https://kms-3.example.com:7373"]);
    assert!(text(&kms::expandEndpoints("https://kms-{3...1}").unwrap_err()).contains("invalid endpoint"));
    assert!(kms::expandEndpoints("").unwrap().is_empty());
}

#[tokio::test]
async fn connect_without_configuration_is_an_error() {
    let _env = env_with(&[]);
    let err = kms::Connect(CancellationToken::new(), None).await.err().expect("no configuration");
    assert!(text(&err).contains("no KMS configuration specified"));
}

#[tokio::test]
async fn connect_builds_the_static_key_kms_from_the_variable() {
    let _env = env_with(&[(SECRET, &secret_value())]);
    let k = kms::Connect(CancellationToken::new(), None).await.unwrap();
    assert_eq!((k.Type, k.DefaultKey.as_str()), (kms::Builtin, "my-key"));
    let dek = k.GenerateKey(&mut GenerateKeyRequest::default()).await.unwrap();
    let back = k.Decrypt(&DecryptRequest { Name: "my-key".into(), Ciphertext: dek.Ciphertext, ..Default::default() }).await.unwrap();
    assert_eq!(back, dek.Plaintext);
}

#[tokio::test]
async fn connect_reads_the_static_key_from_a_file() {
    let file = temp_file("secret", &secret_value());
    let _env = env_with(&[(SECRET_FILE, file.to_str().unwrap())]);
    let k = kms::Connect(CancellationToken::new(), None).await.unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!(k.DefaultKey, "my-key");
}

#[tokio::test]
async fn connect_rejects_a_malformed_static_key() {
    let _env = env_with(&[(SECRET, "no-colon")]);
    assert!(text(&kms::Connect(CancellationToken::new(), None).await.err().unwrap()).contains("invalid secret key format"));
}

#[tokio::test]
async fn connect_to_the_minkms_validates_the_endpoint_and_key_but_has_no_client_yet() {
    let base = [("S3LITE_KMS_SERVER", "https://127.0.0.1:1"), ("S3LITE_KMS_ENCLAVE", "e"), ("S3LITE_KMS_SSE_KEY", "k")];
    let empty_key = [base[0], base[1], base[2], ("S3LITE_KMS_API_KEY", "")];
    let _env = env_with(&empty_key);
    assert!(text(&kms::Connect(CancellationToken::new(), None).await.err().unwrap()).contains("empty private key"));
    drop(_env);
    let _env = env_with(&[base[0], base[1], base[2], ("S3LITE_KMS_API_KEY", "k1:abc")]);
    let k = kms::Connect(CancellationToken::new(), None).await.unwrap();
    assert_eq!((k.Type, k.DefaultKey.as_str()), (kms::MinKMS, "k"));
    assert!(k.GenerateKey(&mut GenerateKeyRequest::default()).await.is_err(), "documented: the MinKMS client is not implemented");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_to_kes_with_an_api_key_generates_and_decrypts_data_keys() {
    let endpoint = start_mock().await;
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", &endpoint), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    let cancel = CancellationToken::new();
    let k = kms::Connect(cancel.clone(), None).await.unwrap();
    assert_eq!((k.Type, k.DefaultKey.as_str()), (kms::MinKES, "my-key"));
    k.CreateKey(&CreateKeyRequest { Name: "my-key".into() }).await.unwrap();
    let ctx = Context(meta(&[("bucket", "bucket/object")]));
    let dek = k.GenerateKey(&mut GenerateKeyRequest { AssociatedData: ctx.clone(), ..Default::default() }).await.unwrap();
    let req = DecryptRequest { Name: "my-key".into(), Ciphertext: dek.Ciphertext.clone(), AssociatedData: ctx, ..Default::default() };
    assert_eq!(k.Decrypt(&req).await.unwrap(), dek.Plaintext);
    let wrong = DecryptRequest { AssociatedData: Context::default(), ..req };
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&k.Decrypt(&wrong).await.unwrap_err()), Some(&kms::ErrDecrypt));
    cancel.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_errors_map_to_kms_errors_and_count_in_the_metrics() {
    let endpoint = start_mock().await;
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", &endpoint), ("S3LITE_KMS_KES_KEY_NAME", "absent"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    let cancel = CancellationToken::new();
    let k = kms::Connect(cancel.clone(), None).await.unwrap();
    let err = k.GenerateKey(&mut GenerateKeyRequest::default()).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ErrKeyNotFound), "{}", text(&err));
    let m = k.Metrics().await.unwrap();
    assert_eq!((m.ReqOK, m.ReqErr, m.ReqFail), (0, 1, 0));
    cancel.cancel();
}

async fn connect_kes(endpoints: &str) -> Box<kms::KMS> {
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", endpoints), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    kms::Connect(CancellationToken::new(), None).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_connection_reports_version_keys_and_duplicate_creates() {
    let endpoint = start_mock().await;
    let k = connect_kes(&endpoint).await;
    assert_eq!(k.Version().await.unwrap(), "mock-1");
    for name in ["my-key", "my-key-2"] {
        k.CreateKey(&CreateKeyRequest { Name: name.into() }).await.unwrap();
    }
    let dup = k.CreateKey(&CreateKeyRequest { Name: "my-key".into() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&dup), Some(&kms::ErrKeyExists));
    let (keys, next) = k.ListKeys(&mut ListRequest { Prefix: "my-".into(), Limit: 1, ..Default::default() }).await.unwrap();
    assert_eq!((keys.iter().map(|i| i.Name.as_str()).collect::<Vec<_>>(), next.as_str()), (vec!["my-key"], "my-key-2"));
    let all = k.ListKeys(&mut ListRequest { Prefix: "*".into(), ..Default::default() }).await.unwrap().0;
    assert_eq!(all.len(), 2, "the `*` prefix lists every key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_status_marks_each_endpoint_online_or_offline() {
    let endpoint = start_mock().await;
    let single = connect_kes(&endpoint).await.Status().await.unwrap();
    assert_eq!((single.Name.as_str(), single.Endpoints.get(&endpoint)), ("s3.lite KES", Some(&s3lite_admin_types::ItemOnline)));
    let dead = "http://127.0.0.1:1";
    let both = connect_kes(&format!("{endpoint},{dead}")).await.Status().await.unwrap();
    assert_eq!(both.Endpoints.get(&endpoint), Some(&s3lite_admin_types::ItemOnline));
    assert_eq!(both.Endpoints.get(dead), Some(&s3lite_admin_types::ItemOffline));
    let only_dead = connect_kes(dead).await.Status().await.unwrap();
    assert_eq!(only_dead.Endpoints.get(dead), Some(&s3lite_admin_types::ItemOffline));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_api_listing_failure_is_an_internal_kms_error() {
    let endpoint = start_mock().await;
    let err = connect_kes(&endpoint).await.APIs().await.unwrap_err();
    let e = s3lite_errkit::find::<_, kms::Error>(&err).expect("a kms::Error");
    assert_eq!((e.Code, e.APICode), (500, "kms:InternalError"), "{}", text(&err));
}
