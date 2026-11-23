//! Contract of the symbols that moved down into `s3lite-services` from the handler files (the services use them, the
//! inbound crate re-exports them): per-bucket config file names (they name objects under `.minio.sys/buckets/<b>/`, so
//! they are on-disk format), the object-layer accessor and the retry predicate used during start-up.

use s3lite_ctx::Ctx;
use anyhow::anyhow;
use s3lite_service_core::cmd::{
    AppState, BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG, canonicalize_e_tag,
    check_disk_fatal_errs, config_retriable_errors, context_canceled, parse_request_token,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_types::cmd::StorageError;

fn assert_policy_and_notification_names() {
    assert_eq!(BUCKET_POLICY_CONFIG, "policy.json");
    assert_eq!(BUCKET_NOTIFICATION_CONFIG, "notification.xml");
    assert_eq!(BUCKET_LIFECYCLE_CONFIG, "lifecycle.xml");
    assert_eq!(BUCKET_SSE_CONFIG, "bucket-encryption.xml");
    assert_eq!(BUCKET_VERSIONING_CONFIG, "versioning.xml");
}

fn assert_object_lock_and_replication_names() {
    assert_eq!(OBJECT_LOCK_CONFIG, "object-lock.xml");
    assert_eq!(BUCKET_TAGGING_CONFIG, "tagging.xml");
    assert_eq!(BUCKET_REPLICATION_CONFIG, "replication.xml");
    assert_eq!(BUCKET_QUOTA_CONFIG_FILE, "quota.json");
    assert_eq!(BUCKET_TARGETS_FILE, "bucket-targets.json");
}

#[test]
fn bucket_config_file_names_are_the_on_disk_names() {
    assert_policy_and_notification_names();
    assert_object_lock_and_replication_names();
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
    assert!(!context_canceled(&ctx));
    let child = ctx.with_timeout(std::time::Duration::from_secs(60));
    assert!(!context_canceled(&child));
    child.cancel();
    assert!(context_canceled(&child));
    assert!(!context_canceled(&ctx));
}

#[test]
fn canonicalize_etag_strips_the_quotes() {
    assert_eq!(canonicalize_e_tag("\"abc\""), "abc");
    assert_eq!(canonicalize_e_tag("abc"), "abc");
    assert_eq!(canonicalize_e_tag("\"\""), "");
}

#[test]
fn start_up_retries_only_the_quorum_and_not_found_family() {
    assert!(!config_retriable_errors(None));
    let transient = anyhow::anyhow!("unexpected EOF");
    assert!(config_retriable_errors(Some(&transient)));
    let timeout = anyhow::anyhow!("i/o timeout");
    assert!(config_retriable_errors(Some(&timeout)));
    let fatal = anyhow::anyhow!("access denied");
    assert!(!config_retriable_errors(Some(&fatal)));
}

#[test]
fn request_tokens_carry_the_node_index_after_the_key_separator() {
    assert_eq!(parse_request_token(""), (String::new(), -1));
    assert_eq!(parse_request_token("plain"), ("plain".to_string(), -1));
}

#[test]
fn drive_fatal_errors_only_stop_the_server_when_every_drive_has_them() {
    let one: Vec<Option<anyhow::Error>> = vec![Some(StorageError::DiskNotDir.into()), None];
    assert!(check_disk_fatal_errs(&one).is_none());
    let all: Vec<Option<anyhow::Error>> = vec![Some(StorageError::DiskNotDir.into()), Some(StorageError::DiskNotDir.into())];
    assert!(check_disk_fatal_errs(&all).is_some());
}
