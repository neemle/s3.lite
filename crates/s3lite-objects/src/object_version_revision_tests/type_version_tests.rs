use super::*;

#[test]
fn a_journal_entry_that_cannot_be_read_has_no_read_quorum() {
    use s3lite_ctx::Ctx;

    let set = crate::restore_generation_tests::erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let quorum = VersionQuorum {
        erasure: &set,
        ctx: &ctx,
        object: ObjectRef::new("reports", "report.csv"),
        drive_count: 4,
    };
    assert_eq!(quorum.entry_read_quorum(&unreadable(&[4, 4])), 5, "a journal entry that is no object version names no quorum: every drive has to be read");
}

#[test]
fn an_object_version_that_can_be_read_names_the_quorum_of_its_layout() {
    use s3lite_ctx::Ctx;

    let set = crate::restore_generation_tests::erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let quorum = VersionQuorum {
        erasure: &set,
        ctx: &ctx,
        object: ObjectRef::new("reports", "report.csv"),
        drive_count: 4,
    };
    assert!(quorum.entry_read_quorum(&encoded(object_info())) <= 4);
}
