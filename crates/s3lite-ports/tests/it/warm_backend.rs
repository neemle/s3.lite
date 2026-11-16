//! `checkWarmBackend`: the probe that decides whether a tier's credentials are good enough, and the error vocabulary
//! around it.
use crate::common::*;
use s3lite_ports::cmd::warm_backend::{
    checkWarmBackend, errIsTierPermError, remoteVersionID, tierDelete, tierGet, tierOp, tierPermErr, tierPut,
    WarmBackendGetOpts, errTierBucketNotFound, errTierInvalidCredentials, probeObject,
};
use s3lite_types::cmd::{BackendDown, BucketNotFound, SignatureDoesNotMatch};
use s3lite_types::reloc::usage::AdminError;

fn backend_down() -> anyhow::Error {
    anyhow::Error::new(BackendDown { Err: "connection refused".to_string() })
}
fn bucket_missing() -> anyhow::Error {
    anyhow::Error::new(BucketNotFound { Bucket: "tier-bucket".to_string(), ..Default::default() })
}
fn bad_signature() -> anyhow::Error {
    anyhow::Error::new(SignatureDoesNotMatch {})
}
fn plain() -> anyhow::Error {
    anyhow::anyhow!("access denied")
}

fn calls(b: &FakeWarmBackend) -> Vec<String> {
    b.calls.lock().unwrap().clone()
}

#[tokio::test]
async fn a_healthy_backend_gets_a_put_get_remove_round_trip() {
    let b = FakeWarmBackend::default();
    checkWarmBackend(&b).await.unwrap();
    assert_eq!(probeObject, "probeobject");
    assert_eq!(
        calls(&b),
        vec!["Put probeobject 5".to_string(), "Get probeobject []".to_string(), "Remove probeobject [v-1]".to_string()],
        "the remove names the version the put returned; the get asks for the latest"
    );
    assert_eq!(&*b.stored.lock().unwrap(), b"s3.lite!", "the probe payload is the 5 byte marker the length announces");
}

#[tokio::test]
async fn a_put_failure_is_a_permission_error_unless_the_backend_is_down() {
    let b = FakeWarmBackend { put_err: Some(plain), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    let perm = s3lite_errkit::find::<_, tierPermErr>(&err).expect("tierPermErr");
    assert_eq!(perm.Op, tierPut);
    assert_eq!(err.to_string(), "failed to perform PUT: access denied");
    assert!(errIsTierPermError(&err));
    assert_eq!(calls(&b).len(), 1, "nothing is read or removed after a failed put");

    let b = FakeWarmBackend { put_err: Some(backend_down), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&err).is_some(), "a down backend is reported as is, not as missing permissions");
    assert!(!errIsTierPermError(&err));
}

#[tokio::test]
async fn a_get_failure_names_the_missing_bucket_or_the_bad_credentials() {
    let b = FakeWarmBackend { get_err: Some(bucket_missing), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    let admin = s3lite_errkit::find::<_, AdminError>(&err).expect("AdminError");
    assert_eq!(admin.Code, "XMinioAdminTierBucketNotFound");
    assert_eq!(admin.StatusCode, 400);
    assert_eq!(admin.Code, errTierBucketNotFound.Code);
    assert_eq!(
        calls(&b),
        vec!["Put probeobject 5".to_string(), "Get probeobject []".to_string(), "Remove probeobject [v-1]".to_string()],
        "the probe object the put stored is removed although the get failed"
    );

    let b = FakeWarmBackend { get_err: Some(bad_signature), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    let admin = s3lite_errkit::find::<_, AdminError>(&err).expect("AdminError");
    assert_eq!(admin.Code, "XMinioAdminTierInvalidCredentials");
    assert_eq!(admin.Message, errTierInvalidCredentials.Message);

    let b = FakeWarmBackend { get_err: Some(plain), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, tierPermErr>(&err).unwrap().Op, tierGet);
    assert_eq!(err.to_string(), "failed to perform GET: access denied");

    let b = FakeWarmBackend { get_err: Some(backend_down), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&err).is_some());
    assert_eq!(calls(&b).len(), 2, "a down backend is not asked to remove anything");
}

#[tokio::test]
async fn a_failed_cleanup_after_a_failed_get_does_not_hide_the_get_error() {
    let b = FakeWarmBackend { get_err: Some(bucket_missing), remove_err: Some(plain), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, AdminError>(&err).expect("AdminError").Code, "XMinioAdminTierBucketNotFound");
    assert_eq!(calls(&b).len(), 3, "the removal was attempted");
}

#[tokio::test]
async fn a_remove_failure_is_a_delete_permission_error() {
    let b = FakeWarmBackend { remove_err: Some(plain), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, tierPermErr>(&err).unwrap().Op, tierDelete);
    assert_eq!(err.to_string(), "failed to perform DELETE: access denied");
    assert_eq!(calls(&b).len(), 3);

    let b = FakeWarmBackend { remove_err: Some(backend_down), ..Default::default() };
    let err = checkWarmBackend(&b).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&err).is_some());
}

#[test]
fn tier_operation_names_and_error_chain_detection() {
    assert_eq!(tierGet.String(), "GET");
    assert_eq!(tierPut.String(), "PUT");
    assert_eq!(tierDelete.String(), "DELETE");
    assert_eq!(tierOp(0).String(), "UNKNOWN");
    assert_eq!(tierOp(9).to_string(), "UNKNOWN");
    let wrapped = anyhow::Error::new(tierPermErr { Op: tierGet, Err: plain() }).context("loading tier");
    assert!(errIsTierPermError(&wrapped), "found anywhere in the chain");
    assert!(!errIsTierPermError(&plain()));
}

#[test]
fn remote_version_ids_and_get_options() {
    let v = remoteVersionID("abc".to_string());
    assert_eq!(v.to_string(), "abc");
    assert_eq!(remoteVersionID::default(), remoteVersionID(String::new()));
    assert_ne!(v, remoteVersionID::default());
    let o = WarmBackendGetOpts::default();
    assert_eq!((o.startOffset, o.length), (0, 0), "the zero value asks for the entire object");
}
