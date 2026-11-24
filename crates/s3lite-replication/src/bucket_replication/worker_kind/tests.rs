use super::WorkerKind;

#[test]
fn a_task_that_is_neither_an_object_nor_a_delete_is_logged_with_the_tag_of_its_worker() {
    assert_eq!(WorkerKind::Mrf.unknown_task(), ("unknown mrf replication type: unknown", "unknown-mrf-replicate-type"));
    for kind in [WorkerKind::Standard, WorkerKind::Large] {
        assert_eq!(kind.unknown_task(), ("unknown replication type: unknown", "unknown-replicate-type"));
    }
}
