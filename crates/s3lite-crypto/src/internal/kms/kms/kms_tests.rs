//! The KMS facade over a connection: the default key, the metrics and the status of a builtin KMS.
use super::*;
use crate::internal::kms::{Context, ERR_DECRYPT, ERR_KEY_EXISTS, ERR_KEY_NOT_FOUND, ERR_NOT_SUPPORTED, new_builtin};
use crate::internal::kms::kms::DEFAULT_LATENCY_BUCKETS;

fn builtin() -> Box<KMS> {
    new_builtin("master", &[7u8; 32]).expect("a builtin KMS")
}

fn kms_error(error: &anyhow::Error) -> Error {
    s3lite_errkit::find::<_, Error>(error).expect("a KMS error in the chain").clone()
}

#[tokio::test]
async fn a_builtin_kms_names_itself_and_is_alone_online() {
    let k = builtin();
    assert_eq!(k.type_, Type::Builtin);
    assert_eq!(k.default_key, "master");
    assert_eq!(k.latency_buckets.len(), DEFAULT_LATENCY_BUCKETS.len());
    assert_eq!(k.latency.len(), k.latency_buckets.len());
    assert_eq!(k.version().await.expect("the version of the builtin KMS"), "v1");

    let error = k.ap_is().await.err().expect("the builtin KMS lists no APIs");
    assert_eq!(kms_error(&error), ERR_NOT_SUPPORTED);

    let status = k.status().await.expect("the status of the builtin KMS");
    assert_eq!(status.name, "s3.lite builtin");
    assert_eq!(status.default_key_id, "master");
    assert_eq!(status.endpoints.get("127.0.0.1"), Some(&admin_types::ITEM_ONLINE));
}

#[tokio::test]
async fn an_empty_key_name_falls_back_to_the_default_key() {
    let k = builtin();
    let mut request = GenerateKeyRequest { associated_data: Context::from([("bucket".to_string(), "bucket/one".to_string())]), ..Default::default() };
    let dek = k.generate_key(&mut request).await.expect("a data key under the default key");
    assert_eq!(request.name, "master", "the empty name of the request is filled in");
    assert_eq!(dek.key_id, "master");
    assert_eq!(dek.plaintext.len(), 32);
    assert_eq!(dek.version, 0, "the builtin KMS does not version its keys");

    let mut mac_request = MACRequest { message: b"a message".to_vec(), ..Default::default() };
    let mac = k.mac(&mut mac_request).await.expect("a MAC under the default key");
    assert_eq!(mac_request.name, "master");
    assert_eq!(mac.len(), 32);

    let mut other = GenerateKeyRequest { name: "another-key".to_string(), ..Default::default() };
    let error = k.generate_key(&mut other).await.err().expect("the builtin KMS has one key only");
    assert_eq!(kms_error(&error), ERR_KEY_NOT_FOUND);
    assert_eq!(other.name, "another-key", "an explicit name is never replaced");
}

#[tokio::test]
async fn a_star_prefix_lists_every_key_of_the_kms() {
    let k = builtin();
    let mut request = ListRequest { prefix: "*".to_string(), ..Default::default() };
    let (keys, continue_at) = k.list_keys(&mut request).await.expect("the listing");
    assert_eq!(request.prefix, "", "the '*' prefix asks for every key");
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].name, "master");
    assert_eq!(continue_at, "", "one key is the whole listing");

    let mut none = ListRequest { prefix: "z".to_string(), ..Default::default() };
    let (keys, _) = k.list_keys(&mut none).await.expect("a prefix that matches nothing");
    assert!(keys.is_empty());
    assert_eq!(none.prefix, "z", "any other prefix is passed through");
}

#[tokio::test]
async fn the_builtin_key_cannot_be_created_again() {
    let k = builtin();
    let error = k.create_key(&CreateKeyRequest { name: "another-key".to_string(), ..Default::default() }).await.err().expect("another key is not supported");
    assert_eq!(kms_error(&error), ERR_NOT_SUPPORTED);

    let error = k.create_key(&CreateKeyRequest { name: "master".to_string(), ..Default::default() }).await.err().expect("the builtin key already exists");
    assert_eq!(kms_error(&error), ERR_KEY_EXISTS);
}

#[tokio::test]
async fn a_generated_data_key_is_decrypted_with_the_same_context() {
    let k = builtin();
    let context = Context::from([("bucket".to_string(), "bucket/one".to_string())]);
    let mut request = GenerateKeyRequest { name: "master".to_string(), associated_data: context.clone() };
    let dek = k.generate_key(&mut request).await.expect("a data key");

    let plaintext = k.decrypt(&DecryptRequest { name: "master".to_string(), ciphertext: dek.ciphertext.clone(), associated_data: context, ..Default::default() }).await.expect("the data key of the same context");
    assert_eq!(plaintext, dek.plaintext);

    let other = Context::from([("bucket".to_string(), "other/one".to_string())]);
    let error = k.decrypt(&DecryptRequest { name: "master".to_string(), ciphertext: dek.ciphertext, associated_data: other, ..Default::default() }).await.err().expect("another context");
    assert_eq!(kms_error(&error), ERR_DECRYPT, "the context is bound to the data key");
}

#[test]
fn the_histogram_counts_the_first_bucket_that_holds_the_latency() {
    let k = builtin();
    k.update_metrics(None, Duration::from_millis(1)); // below the first bound
    k.update_metrics(None, Duration::from_millis(60)); // between the 50 ms and the 100 ms bound
    k.update_metrics(None, Duration::from_millis(20_000)); // beyond the last bound
    let counts: Vec<u64> = k.latency.iter().map(|counter| counter.load(Ordering::SeqCst)).collect();
    assert_eq!(counts, vec![1, 1, 2, 2, 2, 2, 2, 2, 2, 3], "a request counts in its bucket and in every later one");
    assert_eq!(k.req_ok.load(Ordering::SeqCst), 3);
}

#[test]
fn a_server_side_kms_error_counts_as_a_failure() {
    let k = builtin();
    let boom = anyhow::Error::new(Error { code: 500, api_code: "kms:Boom", err: "boom", cause: None });
    let client = anyhow::Error::new(ERR_DECRYPT);
    let other = anyhow::anyhow!("kms: connection refused");
    k.update_metrics(Some(&boom), Duration::from_millis(1));
    k.update_metrics(Some(&client), Duration::from_millis(1));
    k.update_metrics(Some(&other), Duration::from_millis(1));
    assert_eq!((k.req_ok.load(Ordering::SeqCst), k.req_err.load(Ordering::SeqCst), k.req_fail.load(Ordering::SeqCst)), (0, 2, 1), "only a 5xx KMS error is a failure");
}

#[tokio::test]
async fn the_metrics_snapshot_carries_the_counters_and_the_buckets() {
    let k = builtin();
    k.update_metrics(None, Duration::from_millis(1));
    k.update_metrics(None, Duration::from_secs(30));
    let metrics = k.metrics().await.expect("a snapshot of the metrics");
    assert_eq!((metrics.req_ok, metrics.req_err, metrics.req_fail), (2, 0, 0));
    assert_eq!(metrics.latency.len(), k.latency_buckets.len());
    assert_eq!(metrics.latency[&Duration::from_millis(10)], 1, "the fast request counts in the first bucket");
    assert_eq!(metrics.latency[&Duration::from_millis(50)], 1, "and in every later bucket");
    assert_eq!(metrics.latency[&Duration::from_millis(10_000)], 2);
}
/// A KMS connection that refuses every call: only the error paths of the facade need it.
struct Refused;

#[async_trait::async_trait]
impl Conn for Refused {
    async fn version(&self) -> Result<String> {
        Err(anyhow::anyhow!("kms: version unavailable"))
    }
    async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> {
        Err(anyhow::anyhow!("kms: apis unavailable"))
    }
    async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>> {
        Err(anyhow::anyhow!("kms: status unavailable"))
    }
    async fn create_key(&self, _request: &CreateKeyRequest) -> Result<()> {
        Err(anyhow::anyhow!("kms: create unavailable"))
    }
    async fn list_keys(&self, _request: &ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        Err(anyhow::anyhow!("kms: list unavailable"))
    }
    async fn generate_key(&self, _request: &GenerateKeyRequest) -> Result<DEK> {
        Err(anyhow::anyhow!("kms: generate unavailable"))
    }
    async fn decrypt(&self, _request: &DecryptRequest) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!("kms: decrypt unavailable"))
    }
    async fn mac(&self, _request: &MACRequest) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!("kms: mac unavailable"))
    }
}

fn kes(conn: Refused) -> KMS {
    KMS {
        type_: Type::MinKes,
        default_key: "master".to_string(),
        conn: Box::new(conn),
        req_ok: AtomicU64::new(0),
        req_err: AtomicU64::new(0),
        req_fail: AtomicU64::new(0),
        latency_buckets: DEFAULT_LATENCY_BUCKETS.clone(),
        latency: (0..DEFAULT_LATENCY_BUCKETS.len()).map(|_| AtomicU64::new(0)).collect(),
    }
}

#[tokio::test]
async fn a_kms_that_does_not_answer_its_status_makes_the_status_fail() {
    let k = kes(Refused);
    let error = k.status().await.err().expect("a KMS that refuses to answer its status");
    assert_eq!(error.to_string(), "kms: status unavailable", "the answer of the connection is what the status reports");
}

#[tokio::test]
async fn a_mac_under_an_explicit_key_keeps_that_name() {
    let k = builtin();
    let mut request = MACRequest { name: "master".to_string(), message: b"a message".to_vec(), ..Default::default() };
    let mac = k.mac(&mut request).await.expect("a MAC under the named key");
    assert_eq!(request.name, "master", "an explicit key name is never replaced by the default one");
    assert_eq!(mac.len(), 32);
}
