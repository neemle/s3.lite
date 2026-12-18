//! A delete that puts a marker where it removes a version needs room for it: the limit of versions holds as the server
//! holds it, also for a record that holds more versions than the limit allows.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use s3lite_types::cmd::FileInfo;

use super::deleting_state::with_legacy;
use super::deleting_support::{delete_alike, record_of, removal};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, settings};

fn deleting(id: &str, replication: &str) -> FileInfo {
    let mut found = removal(id);
    found.deleted = true;
    found.mark_deleted = !replication.is_empty();
    found.mod_time = Timestamp::from_secs_nanos(500, 0);
    found.replication_state.replication_status_internal = replication.to_string();
    found
}

#[test]
fn a_marker_has_no_room_where_the_limit_of_versions_is_reached() {
    let roomy = settings(MetaPrefix::S3lite, i64::MAX);
    let tight = settings(MetaPrefix::S3lite, 2);
    let marked = record_of(roomy, &[marker_info(FIRST, 100), info(SECOND, 200), info(THIRD, 300)]);
    delete_alike(tight, &marked, &[deleting(FIRST, "COMPLETED")], false, "a marker marked deleted is put back");
    let nulls = record_of(roomy, &[marker_info("", 100), info(SECOND, 200), info(THIRD, 300)]);
    delete_alike(tight, &nulls, &[deleting("", "")], false, "the null marker is put back");
    let legacy = with_legacy(roomy, &[info(SECOND, 200), info(THIRD, 300)]);
    delete_alike(tight, &legacy, &[deleting("", "")], false, "a version of the first form is put back as a marker");
}
