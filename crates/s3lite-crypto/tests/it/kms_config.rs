//! KMS configuration from the environment: which KMS is present, errors for incomplete or conflicting settings,
//! and `Connect` against an in-process KES.
use crate::common::{b64, env_with, meta, temp_file, text};
use super::kes::{api_key, serve, start_mock};
use s3lite_crypto::internal::kms::{self, Context, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest};
use tokio_util::sync::CancellationToken;

const SECRET: &str = "S3LITE_KMS_SECRET_KEY";
const SECRET_FILE: &str = "S3LITE_KMS_SECRET_KEY_FILE";

fn secret_value() -> String {
    format!("my-key:{}", b64(&[7u8; 32]))
}

fn present(pairs: &[(&str, &str)]) -> Result<bool, String> {
    let _env = env_with(pairs);
    kms::is_present().map_err(|error| text(&error))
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
    let kes = [("S3LITE_KMS_KES_ENDPOINT", "https://kes"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_API_KEY", "a")];
    assert_eq!(present(&kes), Ok(true));
    let mtls = [("S3LITE_KMS_KES_ENDPOINT", "https://kes"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_CERT_FILE", "c"), ("S3LITE_KMS_KES_KEY_FILE", "k")];
    assert_eq!(present(&mtls), Ok(true));
}

#[test]
fn conflicting_configurations_are_errors() {
    let kes_static = [("S3LITE_KMS_KES_ENDPOINT", "e"), (SECRET, "k:v")];
    assert!(present(&kes_static).unwrap_err().contains("both KES and static-key"));
    let file = temp_file("both", "x");
    let two = [(SECRET, "k:v"), (SECRET_FILE, file.to_str().unwrap())];
    let error = present(&two).unwrap_err();
    std::fs::remove_file(&file).unwrap();
    assert!(error.contains("invalid configuration for static KMS key"), "{error}");
}

#[test]
fn incomplete_configurations_name_the_missing_variable() {
    let cases: [(&[(&str, &str)], &str); 4] = [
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
fn the_s3lite_kms_is_refused_by_name_whatever_else_is_set() {
    for var in ["S3LITE_KMS_SERVER", "S3LITE_KMS_ENCLAVE", "S3LITE_KMS_SSE_KEY", "S3LITE_KMS_API_KEY"] {
        let got = present(&[(var, "x")]).unwrap_err();
        assert!(got.contains(var) && got.contains("does not support"), "{var}: {got}");
        let with_static = present(&[(var, "x"), (SECRET, "k:v")]).unwrap_err();
        assert!(with_static.contains(var), "{var}: {with_static}");
    }
}

#[test]
fn endpoint_lists_expand_ellipses_and_skip_blanks() {
    assert_eq!(kms::expand_endpoints("https://a:1, ,https://b:2,").unwrap(), vec!["https://a:1", "https://b:2"]);
    let got = kms::expand_endpoints("https://kms-{1...3}.example.com:7373").unwrap();
    assert_eq!(got, vec!["https://kms-1.example.com:7373", "https://kms-2.example.com:7373", "https://kms-3.example.com:7373"]);
    assert!(text(&kms::expand_endpoints("https://kms-{3...1}").unwrap_err()).contains("invalid endpoint"));
    assert!(kms::expand_endpoints("").unwrap().is_empty());
}

#[tokio::test]
async fn connect_without_configuration_is_an_error() {
    let _env = env_with(&[]);
    let error = kms::open_connection(CancellationToken::new(), None).await.err().expect("no configuration");
    assert!(text(&error).contains("no KMS configuration specified"));
}

#[tokio::test]
async fn connect_builds_the_static_key_kms_from_the_variable() {
    let _env = env_with(&[(SECRET, &secret_value())]);
    let k = kms::open_connection(CancellationToken::new(), None).await.unwrap();
    assert_eq!((k.type_, k.default_key.as_str()), (kms::BUILTIN, "my-key"));
    let dek = k.generate_key(&mut GenerateKeyRequest::default()).await.unwrap();
    let back = k.decrypt(&DecryptRequest { name: "my-key".into(), ciphertext: dek.ciphertext, ..Default::default() }).await.unwrap();
    assert_eq!(back, dek.plaintext);
}

#[tokio::test]
async fn connect_reads_the_static_key_from_a_file() {
    let file = temp_file("secret", &secret_value());
    let _env = env_with(&[(SECRET_FILE, file.to_str().unwrap())]);
    let k = kms::open_connection(CancellationToken::new(), None).await.unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!(k.default_key, "my-key");
}

#[tokio::test]
async fn connect_rejects_a_malformed_static_key() {
    let _env = env_with(&[(SECRET, "no-colon")]);
    assert!(text(&kms::open_connection(CancellationToken::new(), None).await.err().unwrap()).contains("invalid secret key format"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_to_kes_with_an_api_key_generates_and_decrypts_data_keys() {
    let endpoint = start_mock().await;
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", &endpoint), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    let cancel = CancellationToken::new();
    let k = kms::open_connection(cancel.clone(), None).await.unwrap();
    assert_eq!((k.type_, k.default_key.as_str()), (kms::MIN_KES, "my-key"));
    k.create_key(&CreateKeyRequest { name: "my-key".into() }).await.unwrap();
    let ctx = Context(meta(&[("bucket", "bucket/object")]));
    let dek = k.generate_key(&mut GenerateKeyRequest { associated_data: ctx.clone(), ..Default::default() }).await.unwrap();
    let request = DecryptRequest { name: "my-key".into(), ciphertext: dek.ciphertext.clone(), associated_data: ctx, ..Default::default() };
    assert_eq!(k.decrypt(&request).await.unwrap(), dek.plaintext);
    let wrong = DecryptRequest { associated_data: Context::default(), ..request };
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&k.decrypt(&wrong).await.unwrap_err()), Some(&kms::ERR_DECRYPT));
    cancel.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_errors_map_to_kms_errors_and_count_in_the_metrics() {
    let endpoint = start_mock().await;
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", &endpoint), ("S3LITE_KMS_KES_KEY_NAME", "absent"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    let cancel = CancellationToken::new();
    let k = kms::open_connection(cancel.clone(), None).await.unwrap();
    let err = k.generate_key(&mut GenerateKeyRequest::default()).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ERR_KEY_NOT_FOUND), "{}", text(&err));
    let metrics = k.metrics().await.unwrap();
    assert_eq!((metrics.req_ok, metrics.req_err, metrics.req_fail), (0, 1, 0));
    cancel.cancel();
}

async fn connect_kes(endpoints: &str) -> Box<kms::KMS> {
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", endpoints), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    kms::open_connection(CancellationToken::new(), None).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_connection_reports_version_keys_and_duplicate_creates() {
    let endpoint = start_mock().await;
    let k = connect_kes(&endpoint).await;
    assert_eq!(k.version().await.unwrap(), "mock-1");
    for name in ["my-key", "my-key-2"] {
        k.create_key(&CreateKeyRequest { name: name.into() }).await.unwrap();
    }
    let dup = k.create_key(&CreateKeyRequest { name: "my-key".into() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&dup), Some(&kms::ERR_KEY_EXISTS));
    let (keys, next) = k.list_keys(&mut ListRequest { prefix: "my-".into(), limit: 1, ..Default::default() }).await.unwrap();
    assert_eq!((keys.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), next.as_str()), (vec!["my-key"], "my-key-2"));
    let all = k.list_keys(&mut ListRequest { prefix: "*".into(), ..Default::default() }).await.unwrap().0;
    assert_eq!(all.len(), 2, "the `*` prefix lists every key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_status_marks_each_endpoint_online_or_offline() {
    let endpoint = start_mock().await;
    let single = connect_kes(&endpoint).await.status().await.unwrap();
    assert_eq!((single.name.as_str(), single.endpoints.get(&endpoint)), ("s3.lite KES", Some(&s3lite_admin_types::ITEM_ONLINE)));
    let dead = "http://127.0.0.1:1";
    let both = connect_kes(&format!("{endpoint},{dead}")).await.status().await.unwrap();
    assert_eq!(both.endpoints.get(&endpoint), Some(&s3lite_admin_types::ITEM_ONLINE));
    assert_eq!(both.endpoints.get(dead), Some(&s3lite_admin_types::ITEM_OFFLINE));
    let only_dead = connect_kes(dead).await.status().await.unwrap();
    assert_eq!(only_dead.endpoints.get(dead), Some(&s3lite_admin_types::ITEM_OFFLINE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_api_listing_maps_the_server_apis_and_fills_missing_members() {
    let endpoint = start_mock().await;
    let apis = connect_kes(&endpoint).await.ap_is().await.unwrap();
    let described: Vec<(&str, &str, i64, i64)> = apis.iter().map(|api| (api.method.as_str(), api.path.as_str(), api.max_body, api.timeout)).collect();
    assert_eq!(described, vec![("GET", "/version", 0, 15), ("POST", "/v1/key/create/{name}", 1_000_000, 15), ("", "", 0, 0)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_api_listing_failure_is_an_internal_kms_error() {
    let endpoint = serve(axum::Router::new()).await;
    let err = connect_kes(&endpoint).await.ap_is().await.unwrap_err();
    let found = s3lite_errkit::find::<_, kms::Error>(&err).expect("a kms::Error");
    assert_eq!((found.code, found.api_code), (500, "kms:InternalError"), "{}", text(&err));
}

#[test]
fn an_empty_or_unreadable_key_file_setting_counts_as_absent_or_present_by_what_the_path_is() {
    assert_eq!(present(&[(SECRET_FILE, "")]), Ok(false), "an empty path counts as absent");
    let file = temp_file("not-a-dir", "x");
    let below_a_file = format!("{}/below", file.to_str().unwrap());
    let result = present(&[(SECRET_FILE, &below_a_file)]);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(result, Ok(true), "only a missing file counts as absent: a path that cannot be looked up is an explicit setting");
}

#[tokio::test]
async fn connect_reports_a_key_file_that_cannot_be_read() {
    let file = temp_file("below-a-file", "x");
    let below_a_file = format!("{}/below", file.to_str().unwrap());
    let _env = env_with(&[(SECRET_FILE, &below_a_file)]);
    let error = kms::open_connection(CancellationToken::new(), None).await.err().expect("an unreadable key file");
    std::fs::remove_file(&file).unwrap();
    assert!(text(&error).to_lowercase().contains("not a directory"), "{}", text(&error));
}

#[test]
fn a_client_key_without_its_certificate_is_incomplete() {
    let pairs = [("S3LITE_KMS_KES_ENDPOINT", "e"), ("S3LITE_KMS_KES_KEY_NAME", "k"), ("S3LITE_KMS_KES_KEY_FILE", "key.pem")];
    assert!(present(&pairs).unwrap_err().contains("missing 'S3LITE_KMS_KES_CERT_FILE'"));
}

#[tokio::test]
async fn connect_passes_on_the_configuration_errors_of_is_present() {
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", "e"), (SECRET, "k:v")]);
    let error = kms::open_connection(CancellationToken::new(), None).await.err().expect("conflicting configuration");
    assert!(text(&error).contains("both KES and static-key"), "{}", text(&error));
}
