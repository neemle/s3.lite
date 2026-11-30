use super::*;
use crate::MethodNotAllowed;
use crate::internal::bucket::replication::VersionPurgeStatusType;

fn marker() -> ObjectInfo {
    ObjectInfo { delete_marker: true, ..Default::default() }
}

#[test]
fn a_version_is_taken_as_read_when_it_was_read_or_is_a_delete_marker_that_reads_as_not_allowed() {
    let not_allowed = || Error::new(MethodNotAllowed { bucket: "bucket".into(), object: "key".into(), ..Default::default() });
    assert!(ExpireAuthorizer::readable(&ObjectInfo::default(), None).is_ok(), "a version that was read");
    assert!(ExpireAuthorizer::readable(&marker(), Some(not_allowed())).is_ok(), "a delete marker reads as not allowed");
    let purging = ObjectInfo { version_purge_status: VersionPurgeStatusType("PENDING".to_string()), ..Default::default() };
    assert!(ExpireAuthorizer::readable(&purging, Some(not_allowed())).is_ok(), "so does a version that is being purged");
    // a version that reads as not allowed and is neither, a missing version and any other failure stop the delete
    assert!(ExpireAuthorizer::readable(&ObjectInfo::default(), Some(not_allowed())).is_err());
    assert_eq!(ExpireAuthorizer::readable(&marker(), Some(anyhow::anyhow!("the version is not found"))).unwrap_err().to_string(), "the version is not found");
}

use crate::BatchJobExpire;
use crate::batch_expire::parse_tag::is_err_object_locked;
use std::collections::HashMap;

/// The authorizer of the deletes of one key, for a submitter the job knows nothing more about.
fn authorizer() -> ExpireAuthorizer {
    ExpireAuthorizer { expire: Arc::new(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), principal: BatchJobPrincipal::default(), ctx: Ctx::background(), name: "a.jpg".to_string() }
}

/// A version Object Lock protects with a legal hold.
fn held() -> ObjectInfo {
    ObjectInfo { user_defined: HashMap::from([("X-Amz-Object-Lock-Legal-Hold".to_string(), "ON".to_string())]), ..Default::default() }
}

#[tokio::test]
async fn a_version_under_a_legal_hold_is_left_in_place_rather_than_deleted() {
    let check = authorizer().into_delete_check("v-1".to_string());

    let error = check(held(), None).await.expect_err("a version Object Lock protects is not deleted");
    assert!(is_err_object_locked(&error), "the delete says the object is locked, which the expire run counts as skipped: {error}");
    assert_eq!(error.to_string(), "Object is WORM protected and cannot be overwritten: photos/a.jpg(v-1)", "the refusal names the version it would have deleted");
}

#[tokio::test]
async fn a_version_that_cannot_be_read_stops_the_delete_without_being_authorised() {
    let check = authorizer().into_delete_check("v-1".to_string());

    let error = check(ObjectInfo::default(), Some(anyhow::anyhow!("the version is not found"))).await.expect_err("an unreadable version is not deleted");
    assert_eq!(error.to_string(), "the version is not found", "the reason the read failed is handed back as it is");
}

#[tokio::test]
async fn a_purge_that_holds_no_versions_needs_no_authorization() {
    let check = authorizer().into_purge_check();

    check(Vec::new()).await.expect("there is no version to ask about");
}
use crate::AppState;

// The authorizer of the deletes of one key, for a submitter the job evaluates against the policy port of the process state.
fn state(policies: crate::tests::TestBatchPolicies) -> &'static AppState {
    crate::tests::state_with_policies(crate::tests::TestIam::empty_and_ready(), Arc::new(policies))
}

fn authorizer_as(app: &'static AppState, owner: bool) -> ExpireAuthorizer {
    ExpireAuthorizer {
        expire: Arc::new(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }),
        principal: BatchJobPrincipal { auth: Some(crate::AuthCtx::of(app)), ctx: Some(Ctx::background()), access_key: "worker-key".to_string(), parent_user: "worker-key".to_string(), owner, ..Default::default() },
        ctx: Ctx::background(),
        name: "a.jpg".to_string(),
    }
}

#[tokio::test]
async fn a_version_the_submitter_may_delete_is_authorised_for_every_action_of_the_delete() {
    let app = state(crate::tests::TestBatchPolicies::default());
    let check = authorizer_as(app, true).into_delete_check("v-1".to_string());

    check(ObjectInfo::default(), None).await.expect("the account itself may expire any version of the key");
}

#[tokio::test]
async fn a_version_the_submitter_is_not_allowed_to_delete_is_refused() {
    let app = state(crate::tests::TestBatchPolicies::default());
    let check = authorizer_as(app, false).into_delete_check("v-1".to_string());

    let error = check(ObjectInfo::default(), None).await.expect_err("a submitter with no policy for the delete cannot expire the version");
    assert!(crate::is_batch_job_authz_error(&error), "a refusal of the submitter is a decision about the job, not an outage");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg (versionId v-1)", "the delete is refused for the first of the four actions it needs");
}

#[tokio::test]
async fn a_delete_marker_that_reads_as_not_allowed_is_still_authorised_before_it_is_dropped() {
    let app = state(crate::tests::TestBatchPolicies::default());
    let not_allowed = || Error::new(MethodNotAllowed { bucket: "photos".into(), object: "a.jpg".into(), ..Default::default() });
    let check = authorizer_as(app, true).into_delete_check("v-1".to_string());

    check(marker(), Some(not_allowed())).await.expect("a delete marker is a version the expire job removes");
}

#[tokio::test]
async fn a_purge_is_authorised_for_every_version_it_holds() {
    let app = state(crate::tests::TestBatchPolicies::default());
    let versions = vec![ObjectInfo { version_id: "v-1".to_string(), ..Default::default() }, ObjectInfo { version_id: "v-2".to_string(), user_tags: "class=secret".to_string(), ..Default::default() }];

    authorizer_as(app, true).into_purge_check()(versions.clone()).await.expect("the account itself may purge the versions of the key");

    let error = authorizer_as(app, false).into_purge_check()(versions).await.expect_err("a submitter with no policy cannot purge the current version either");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg (versionId v-1)", "the purge stops at the first version it may not delete");
}
