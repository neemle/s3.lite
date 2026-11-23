//! When the remote copy of a transitioned object is queued for removal from its tier, and which version a lookup asks for.

use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_service_core::cmd::BucketVersioningQueries;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::Jentry;
use crate::ObjSweeper;
use s3lite_types::cmd::TransitionedObject;
use s3lite_service_core::cmd::delete_object_from_remote_tier;
use crate::new_obj_sweeper;
use crate::cmd::new_tier_config_mgr;
fn transitioned(status: &str) -> TransitionedObject {
    TransitionedObject {
        name: "remote-name".to_string(),
        version_id: "remote-version".to_string(),
        tier: "COLD".to_string(),
        status: status.to_string(),
        ..Default::default()
    }
}

fn sweeper(versioned: bool, suspended: bool, version_id: &str, status: &str) -> ObjSweeper {
    let mut sweeper = new_obj_sweeper("bucket", "object");
    sweeper.with_versioning(versioned, suspended).with_version(version_id).set_transition_state(transitioned(status));
    sweeper
}

#[test]
fn a_new_sweeper_names_the_object_and_nothing_else() {
    let sweeper = new_obj_sweeper("bucket", "object");
    assert_eq!((sweeper.bucket.as_str(), sweeper.object.as_str()), ("bucket", "object"));
    assert!(!sweeper.versioned && !sweeper.suspended && sweeper.version_id.is_empty() && sweeper.transition_tier.is_empty());
}

#[test]
fn the_lookup_asks_for_the_version_the_request_names() {
    let options = sweeper(true, false, "v1", "").get_opts();
    assert_eq!((options.version_id.as_str(), options.versioned, options.version_suspended), ("v1", true, false));
}

#[test]
fn the_lookup_of_a_suspended_bucket_without_version_asks_for_the_null_version() {
    let options = sweeper(true, true, "", "").get_opts();
    assert_eq!(options.version_id, NULL_VERSION_ID);
    assert!(options.version_suspended);
    let named = sweeper(true, true, "v1", "").get_opts();
    assert_eq!(named.version_id, "v1", "a named version stays named");
    assert!(sweeper(false, false, "", "").get_opts().version_id.is_empty());
}

#[test]
fn the_transition_state_is_taken_from_the_object_info() {
    let sweeper = sweeper(false, false, "", lifecycle::TRANSITION_COMPLETE);
    assert_eq!(
        (sweeper.transition_tier.as_str(), sweeper.transition_status.as_str(), sweeper.remote_object.as_str(), sweeper.transition_version_id.as_str()),
        ("COLD", lifecycle::TRANSITION_COMPLETE, "remote-name", "remote-version")
    );
}

#[test]
fn an_object_that_never_finished_its_transition_has_no_remote_copy_to_remove() {
    for status in ["", "pending"] {
        let (entry, remove) = sweeper(false, false, "", status).should_remove_remote_object();
        assert!(!remove, "status {status:?}");
        assert!(entry.tier_name.is_empty() && entry.remote_object.is_empty());
    }
}

fn removal_of(sweeper: &ObjSweeper) -> Option<Jentry> {
    let (entry, remove) = sweeper.should_remove_remote_object();
    remove.then_some(entry)
}

#[test]
fn the_remote_copy_goes_unless_a_delete_marker_is_all_that_is_added() {
    let table = [
        ("unversioned", sweeper(false, false, "", lifecycle::TRANSITION_COMPLETE), true),
        ("suspended without version", sweeper(true, true, "", lifecycle::TRANSITION_COMPLETE), true),
        ("suspended with version", sweeper(true, true, "v1", lifecycle::TRANSITION_COMPLETE), true),
        ("versioned with version", sweeper(true, false, "v1", lifecycle::TRANSITION_COMPLETE), true),
        ("versioned without version", sweeper(true, false, "", lifecycle::TRANSITION_COMPLETE), false),
    ];
    for (label, sweeper, removed) in table {
        assert_eq!(removal_of(&sweeper).is_some(), removed, "{label}");
    }
}

#[test]
fn the_journal_entry_names_the_remote_object_and_where_it_came_from() {
    let entry = removal_of(&sweeper(false, false, "", lifecycle::TRANSITION_COMPLETE)).unwrap();
    assert_eq!(
        (entry.bucket.as_str(), entry.object.as_str(), entry.remote_object.as_str(), entry.remote_version_id.as_str(), entry.tier_name.as_str()),
        ("bucket", "object", "remote-name", "remote-version", "COLD")
    );
}

#[tokio::test]
async fn a_remote_copy_of_an_unknown_tier_cannot_be_deleted() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.tiers.tier_config_mgr.write().replace(Arc::new(new_tier_config_mgr(&app.repl, app.host_ports())));
    let error = delete_object_from_remote_tier(&app.tiers, &Ctx::background(), "remote-name", "remote-version", "GONE").await.unwrap_err();
    assert!(error.to_string().contains("not found"), "{error:#}");
}
