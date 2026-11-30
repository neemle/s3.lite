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