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
