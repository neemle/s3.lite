//! Contract of the symbols that moved down into `s3lite-services` from the handler files (the services use them, the
//! inbound crate re-exports them): per-bucket config file names (they name objects under `.minio.sys/buckets/<b>/`, so
//! they are on-disk format), the object-layer accessor and the retry predicate used during start-up.
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_types::cmd::StorageError;

#[test]
fn bucket_config_file_names_are_the_on_disk_names() {
    assert_eq!(bucketPolicyConfig, "policy.json");
    assert_eq!(bucketNotificationConfig, "notification.xml");
    assert_eq!(bucketLifecycleConfig, "lifecycle.xml");
    assert_eq!(bucketSSEConfig, "bucket-encryption.xml");
    assert_eq!(bucketVersioningConfig, "versioning.xml");
    assert_eq!(objectLockConfig, "object-lock.xml");
    assert_eq!(bucketTaggingConfig, "tagging.xml");
    assert_eq!(bucketReplicationConfig, "replication.xml");
    assert_eq!(bucketQuotaConfigFile, "quota.json");
    assert_eq!(bucketTargetsFile, "bucket-targets.json");
}

#[test]
fn the_object_layer_accessor_is_empty_until_the_engine_is_installed() {
    let state = AppState::new();
    assert!(state.infra.object_layer().is_none());
    *state.infra.objects.write() = None;
    assert!(state.infra.object_layer().is_none());
}

#[test]
fn a_fresh_context_is_not_cancelled_and_a_cancelled_one_is() {
    let ctx = Ctx::background();
    assert!(!contextCanceled(&ctx));
    let child = ctx.with_timeout(std::time::Duration::from_secs(60));
    assert!(!contextCanceled(&child));
    child.cancel();
    assert!(contextCanceled(&child));
    assert!(!contextCanceled(&ctx));
}

#[test]
fn canonicalize_etag_strips_the_quotes() {
    assert_eq!(canonicalizeETag("\"abc\""), "abc");
    assert_eq!(canonicalizeETag("abc"), "abc");
    assert_eq!(canonicalizeETag("\"\""), "");
}

#[test]
fn start_up_retries_only_the_quorum_and_not_found_family() {
    assert!(!configRetriableErrors(None));
    let transient = anyhow::anyhow!("unexpected EOF");
    assert!(configRetriableErrors(Some(&transient)));
    let timeout = anyhow::anyhow!("i/o timeout");
    assert!(configRetriableErrors(Some(&timeout)));
    let fatal = anyhow::anyhow!("access denied");
    assert!(!configRetriableErrors(Some(&fatal)));
}

#[test]
fn request_tokens_carry_the_node_index_after_the_key_separator() {
    assert_eq!(parseRequestToken(""), (String::new(), -1));
    assert_eq!(parseRequestToken("plain"), ("plain".to_string(), -1));
}

#[test]
fn drive_fatal_errors_only_stop_the_server_when_every_drive_has_them() {
    let one: Vec<Option<anyhow::Error>> = vec![Some(StorageError::DiskNotDir.into()), None];
    assert!(checkDiskFatalErrs(&one).is_none());
    let all: Vec<Option<anyhow::Error>> = vec![Some(StorageError::DiskNotDir.into()), Some(StorageError::DiskNotDir.into())];
    assert!(checkDiskFatalErrs(&all).is_some());
}
