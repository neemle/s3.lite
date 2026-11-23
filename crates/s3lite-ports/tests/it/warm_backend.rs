//! `checkWarmBackend`: the probe that decides whether a tier's credentials are good enough, and the error vocabulary
//! around it.
use anyhow::anyhow;
use crate::common::FakeWarmBackend;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::cmd::warm_backend::{
    check_warm_backend, err_is_tier_perm_error, RemoteVersionID, TIER_DELETE, TIER_GET, TierOp, TierPermErr, TIER_PUT,
    WarmBackendGetOpts, ERR_TIER_BUCKET_NOT_FOUND, ERR_TIER_INVALID_CREDENTIALS, PROBE_OBJECT,
};
use s3lite_types::cmd::{BackendDown, BucketNotFound, SignatureDoesNotMatch};
use s3lite_types::reloc::usage::AdminError;

fn backend_down() -> anyhow::Error {
    anyhow::Error::new(BackendDown { err: "connection refused".to_string() })
}
fn bucket_missing() -> anyhow::Error {
    anyhow::Error::new(BucketNotFound { bucket: "tier-bucket".to_string(), ..Default::default() })
}
fn bad_signature() -> anyhow::Error {
    anyhow::Error::new(SignatureDoesNotMatch {})
}
fn plain() -> anyhow::Error {
    anyhow::anyhow!("access denied")
}

fn calls(fake_warm_backend: &FakeWarmBackend) -> Vec<String> {
    fake_warm_backend.calls.lock().unwrap().clone()
}

#[tokio::test]
async fn a_healthy_backend_gets_a_put_get_remove_round_trip() {
    let fake_warm_backend = FakeWarmBackend::default();
    check_warm_backend(&fake_warm_backend).await.unwrap();
    assert_eq!(PROBE_OBJECT, "probeobject");
    assert_eq!(
        calls(&fake_warm_backend),
        vec!["Put probeobject 5".to_string(), "Get probeobject []".to_string(), "Remove probeobject [v-1]".to_string()],
        "the remove names the version the put returned; the get asks for the latest"
    );
    assert_eq!(&*fake_warm_backend.stored.lock().unwrap(), b"s3.lite!", "the probe payload is the 5 byte marker the length announces");
}

#[tokio::test]
async fn a_put_failure_is_a_permission_error_unless_the_backend_is_down() {
    let fake_warm_backend = FakeWarmBackend { put_err: Some(plain), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    let perm = s3lite_errkit::find::<_, TierPermErr>(&error).expect("tierPermErr");
    assert_eq!(perm.op, TIER_PUT);
    assert_eq!(error.to_string(), "failed to perform PUT: access denied");
    assert!(err_is_tier_perm_error(&error));
    assert_eq!(calls(&fake_warm_backend).len(), 1, "nothing is read or removed after a failed put");

    let fake_warm_backend = FakeWarmBackend { put_err: Some(backend_down), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&error).is_some(), "a down backend is reported as is, not as missing permissions");
    assert!(!err_is_tier_perm_error(&error));
}

#[tokio::test]
async fn a_get_failure_names_the_missing_bucket_or_the_bad_credentials() {
    let fake_warm_backend = FakeWarmBackend { get_err: Some(bucket_missing), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    let admin = s3lite_errkit::find::<_, AdminError>(&error).expect("AdminError");
    assert_eq!(admin.code, "XMinioAdminTierBucketNotFound");
    assert_eq!(admin.status_code, 400);
    assert_eq!(admin.code, ERR_TIER_BUCKET_NOT_FOUND.code);
    assert_eq!(
        calls(&fake_warm_backend),
        vec!["Put probeobject 5".to_string(), "Get probeobject []".to_string(), "Remove probeobject [v-1]".to_string()],
        "the probe object the put stored is removed although the get failed"
    );

    let fake_warm_backend = FakeWarmBackend { get_err: Some(bad_signature), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    let admin = s3lite_errkit::find::<_, AdminError>(&error).expect("AdminError");
    assert_eq!(admin.code, "XMinioAdminTierInvalidCredentials");
    assert_eq!(admin.message, ERR_TIER_INVALID_CREDENTIALS.message);

    let fake_warm_backend = FakeWarmBackend { get_err: Some(plain), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, TierPermErr>(&error).unwrap().op, TIER_GET);
    assert_eq!(error.to_string(), "failed to perform GET: access denied");

    let fake_warm_backend = FakeWarmBackend { get_err: Some(backend_down), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&error).is_some());
    assert_eq!(calls(&fake_warm_backend).len(), 2, "a down backend is not asked to remove anything");
}

#[tokio::test]
async fn a_failed_cleanup_after_a_failed_get_does_not_hide_the_get_error() {
    let fake_warm_backend = FakeWarmBackend { get_err: Some(bucket_missing), remove_err: Some(plain), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, AdminError>(&error).expect("AdminError").code, "XMinioAdminTierBucketNotFound");
    assert_eq!(calls(&fake_warm_backend).len(), 3, "the removal was attempted");
}

#[tokio::test]
async fn a_remove_failure_is_a_delete_permission_error() {
    let fake_warm_backend = FakeWarmBackend { remove_err: Some(plain), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, TierPermErr>(&error).unwrap().op, TIER_DELETE);
    assert_eq!(error.to_string(), "failed to perform DELETE: access denied");
    assert_eq!(calls(&fake_warm_backend).len(), 3);

    let fake_warm_backend = FakeWarmBackend { remove_err: Some(backend_down), ..Default::default() };
    let error = check_warm_backend(&fake_warm_backend).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&error).is_some());
}

#[test]
fn tier_operation_names_and_error_chain_detection() {
    assert_eq!(TIER_GET.string(), "GET");
    assert_eq!(TIER_PUT.string(), "PUT");
    assert_eq!(TIER_DELETE.string(), "DELETE");
    assert_eq!(TierOp(0).string(), "UNKNOWN");
    assert_eq!(TierOp(9).to_string(), "UNKNOWN");
    let wrapped = anyhow::Error::new(TierPermErr { op: TIER_GET, err: plain() }).context("loading tier");
    assert!(err_is_tier_perm_error(&wrapped), "found anywhere in the chain");
    assert!(!err_is_tier_perm_error(&plain()));
}

#[test]
fn remote_version_ids_and_get_options() {
    let remote_version_id = RemoteVersionID("abc".to_string());
    assert_eq!(remote_version_id.to_string(), "abc");
    assert_eq!(RemoteVersionID::default(), RemoteVersionID(String::new()));
    assert_ne!(remote_version_id, RemoteVersionID::default());
    let warm_backend_get_opts = WarmBackendGetOpts::default();
    assert_eq!((warm_backend_get_opts.start_offset, warm_backend_get_opts.length), (0, 0), "the zero value asks for the entire object");
}
