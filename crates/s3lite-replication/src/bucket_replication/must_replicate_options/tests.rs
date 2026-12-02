use super::*;
use crate::internal::http as xhttp;

#[test]
fn the_status_of_the_options_is_the_recorded_one_or_the_default_when_nothing_is_recorded() {
    let mut options = MustReplicateOptions::default();
    assert_eq!(options.replication_status(), replication::StatusType::default(), "nothing recorded: the default status");
    options.meta.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), "COMPLETED".to_string());
    assert_eq!(options.replication_status(), *replication::COMPLETED, "the header written by a replica wins");
}

#[test]
fn the_two_kinds_of_scheduled_work_are_told_apart_by_the_operation() {
    let mut options = MustReplicateOptions { op_type: replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    assert!(!options.is_existing_object_replication() && !options.is_metadata_replication(), "a plain put is neither");
    options.op_type = replication::EXISTING_OBJECT_REPLICATION_TYPE;
    assert!(options.is_existing_object_replication() && !options.is_metadata_replication());
    options.op_type = replication::METADATA_REPLICATION_TYPE;
    assert!(options.is_metadata_replication() && !options.is_existing_object_replication());
}