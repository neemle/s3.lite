use crate::*;

#[test]
fn a_purge_that_cannot_read_a_drive_reports_a_write_quorum_failure() {
    let error = crate::delete_all_errors::err_delete_all_history_unavailable();

    assert!(s3lite_errkit::has(&error, &InsufficientWriteQuorum::default()), "the caller of a purge must see the quorum failure: {error:#}");
    assert!(format!("{error:?}").contains("cannot be read or decoded"), "the report must say why the purge stopped: {error:?}");
}
