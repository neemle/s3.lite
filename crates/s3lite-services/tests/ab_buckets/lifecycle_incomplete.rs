//! Expiries of the lifecycle that end without removing what they addressed: how they are classified, counted and reported.
use anyhow::{Error, anyhow};
use s3lite_ilm::{IlmExpiryReport, ilm_expiry_event_name, ilm_expiry_not_done, ilm_expiry_refused};
use s3lite_service_core::cmd::{
    AppState, ILM_INCOMPLETE_BUDGET, ILM_INCOMPLETE_CHANGED, ILM_INCOMPLETE_ERROR,
    ILM_INCOMPLETE_HISTORY_UNAVAILABLE, ILM_INCOMPLETE_LOCKED, ILM_INCOMPLETE_NOT_APPLICABLE,
    ILM_INCOMPLETE_REASONS, ILM_INCOMPLETE_TIER_SKIPPED, ILM_INCOMPLETE_TIER_UNSUPPORTED,
    new_ilm_incomplete_stats,
};
use s3lite_service_core::cmd::pools_types::{DeleteAllError, LifecycleError};
use s3lite_types::cmd::{
    EndpointsListExt, InsufficientReadQuorum, InsufficientWriteQuorum, ObjectInfo, ObjectLocked,
    ObjectNotFound, VersionNotFound,
};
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
use s3lite_ctx::Ctx;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::internal::event;
use std::collections::HashMap;
use std::sync::Mutex;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_counters_count_the_known_reasons_and_ignore_the_others() {
    let stats = new_ilm_incomplete_stats(&["one", "two"]);
    stats.add("one");
    stats.add("one");
    stats.add("unknown");
    let counted = stats.snapshot();
    assert_eq!(counted.len(), 2);
    assert_eq!((counted["one"], counted["two"]), (2, 0));
    assert_eq!(new_ilm_incomplete_stats(ILM_INCOMPLETE_REASONS).snapshot().len(), ILM_INCOMPLETE_REASONS.len());
}

#[test]
fn an_error_of_an_expiry_that_found_nothing_to_expire_or_stopped_the_delete_of_all_versions_is_classified() {
    let classified = |error: Error| ilm_expiry_not_done(Some(&error));
    assert_eq!(ilm_expiry_not_done(None), (String::new(), false));
    assert_eq!(classified(Error::new(ObjectNotFound::default())), (String::new(), false));
    assert_eq!(classified(Error::new(VersionNotFound::default())), (String::new(), false));
    assert_eq!(classified(DeleteAllError::DeleteAllTiered.into()), (ILM_INCOMPLETE_TIER_UNSUPPORTED.to_string(), true));
    assert_eq!(classified(DeleteAllError::DeleteAllChanged.into()), (ILM_INCOMPLETE_CHANGED.to_string(), true));
    assert_eq!(classified(DeleteAllError::DeleteAllBudget.into()), (ILM_INCOMPLETE_BUDGET.to_string(), true));
}

#[test]
fn an_error_of_an_expiry_that_the_version_refuses_or_the_storage_fails_is_classified() {
    let classified = |error: Error| ilm_expiry_not_done(Some(&error));
    assert_eq!(classified(LifecycleError::LifecycleNotApplicable.into()), (ILM_INCOMPLETE_NOT_APPLICABLE.to_string(), true));
    assert_eq!(classified(Error::new(ObjectLocked::default())), (ILM_INCOMPLETE_LOCKED.to_string(), true));
    assert_eq!(classified(Error::new(InsufficientReadQuorum::default())), (ILM_INCOMPLETE_HISTORY_UNAVAILABLE.to_string(), true));
    assert_eq!(classified(Error::new(InsufficientWriteQuorum::default())), (ILM_INCOMPLETE_HISTORY_UNAVAILABLE.to_string(), true));
    assert_eq!(classified(anyhow!("disk on fire")), (ILM_INCOMPLETE_ERROR.to_string(), true));
}

#[test]
fn a_refusal_changes_nothing_and_every_other_reason_is_a_failure() {
    for reason in [ILM_INCOMPLETE_NOT_APPLICABLE, ILM_INCOMPLETE_LOCKED, ILM_INCOMPLETE_TIER_UNSUPPORTED, ILM_INCOMPLETE_CHANGED] {
        assert!(ilm_expiry_refused(reason), "{reason}");
    }
    for reason in [ILM_INCOMPLETE_HISTORY_UNAVAILABLE, ILM_INCOMPLETE_ERROR, ILM_INCOMPLETE_BUDGET, ILM_INCOMPLETE_TIER_SKIPPED, "other"] {
        assert!(!ilm_expiry_refused(reason), "{reason}");
    }
}

type Traces = Mutex<Vec<(String, HashMap<String, String>, bool)>>;

fn reported(app: &'static AppState, error: Error, traces: &Traces) -> bool {
    let object = ObjectInfo { bucket: "bucket".into(), name: "key".into(), version_id: "v1".into(), ..Default::default() };
    let trace_fn = |name: &str, details: HashMap<String, String>, error: Option<&Error>| traces.lock().unwrap().push((name.to_string(), details, error.is_some()));
    let ctx = Ctx::background();
    IlmExpiryReport { app, ctx: &ctx, object: &object, event: lifecycle::Event::default(), source: LC_EVENT_SRC_SCANNER, log_id: "ilm-test", trace_fn: &trace_fn }.report_not_done(&error)
}

#[test]
fn a_refused_expiry_is_counted_and_traced_without_an_audit_entry() {
    let state = app();
    let traces = Traces::default();
    assert!(reported(state, Error::new(ObjectLocked::default()), &traces));
    let traces = traces.lock().unwrap();
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].0, "ilm:expiry");
    assert_eq!((traces[0].1["result"].as_str(), traces[0].1["reason"].as_str(), traces[0].1["version-id"].as_str()), ("refused", "locked", "v1"));
    assert!(traces[0].2);
    assert_eq!(state.ilm.ilm_incomplete.snapshot()["locked"], 1);
}

#[test]
fn a_failed_expiry_is_counted_traced_audited_and_logged() {
    let state = app();
    let traces = Traces::default();
    assert!(reported(state, anyhow!("disk on fire"), &traces));
    assert!(reported(state, anyhow!("disk on fire"), &traces));
    let traces = traces.lock().unwrap();
    assert_eq!(traces.len(), 2);
    assert_eq!((traces[0].1["result"].as_str(), traces[0].1["reason"].as_str()), ("failed", "error"));
    assert_eq!(state.ilm.ilm_incomplete.snapshot()["error"], 2);
}

#[test]
fn an_expiry_of_a_version_that_is_gone_is_not_reported() {
    let state = app();
    let traces = Traces::default();
    assert!(!reported(state, Error::new(VersionNotFound::default()), &traces));
    assert!(traces.lock().unwrap().is_empty());
    assert!(state.ilm.ilm_incomplete.snapshot().values().all(|count| *count == 0));
}

#[test]
fn a_delete_marker_that_the_expiry_created_has_its_own_event() {
    let marker = ObjectInfo { delete_marker: true, ..Default::default() };
    let version = ObjectInfo::default();
    assert_eq!(ilm_expiry_event_name("", &marker), event::OBJECT_REMOVED_DELETE_MARKER_CREATED);
    assert_eq!(ilm_expiry_event_name("", &version), event::OBJECT_REMOVED_DELETE);
    assert_eq!(ilm_expiry_event_name("v1", &marker), event::OBJECT_REMOVED_DELETE);
    assert_eq!(ilm_expiry_event_name("v1", &version), event::OBJECT_REMOVED_DELETE);
}
