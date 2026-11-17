//! Upstream upstream #240: a lifecycle expiry delete (delete marker, noncurrent purge) replicates like any other delete.
//! The decision is taken inside `DeleteObject` (the `EvalMetadataFn` the expiry paths install); what the layer returns
//! as pending turns into the replication task these tests pin.
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectInfo;
use s3lite_services::cmd::*;
use s3lite_services::internal::bucket::replication;

fn pending_marker() -> ObjectInfo {
    ObjectInfo {
        Name: "k".into(),
        VersionID: "dm-1".into(),
        DeleteMarker: true,
        ReplicationStatus: replication::Pending.clone(),
        ..Default::default()
    }
}

#[test]
fn an_expiry_delete_marker_pending_replication_becomes_a_marker_task() {
    let t = ilmExpiryReplicationTask("b", "k", &pending_marker()).expect("pending marker is queued");
    assert_eq!(t.Bucket, "b");
    assert_eq!(t.DeletedObject.ObjectName, "k");
    assert_eq!(t.DeletedObject.DeleteMarkerVersionID, "dm-1");
    assert_eq!(t.DeletedObject.VersionID, "", "a marker task names the marker, not a purged version");
    assert!(t.DeletedObject.DeleteMarker);
    assert!(!t.isVersionPurge());
    assert_eq!(t.EventType, ReplicateILMDelete);
}

#[test]
fn a_noncurrent_version_expiry_pending_purge_becomes_a_purge_task() {
    let oi = ObjectInfo {
        Name: "k".into(),
        VersionID: "v-7".into(),
        VersionPurgeStatus: replication::VersionPurgePending.clone(),
        ..Default::default()
    };
    let t = ilmExpiryReplicationTask("b", "k", &oi).expect("pending purge is queued");
    assert_eq!(t.DeletedObject.VersionID, "v-7");
    assert_eq!(t.DeletedObject.DeleteMarkerVersionID, "");
    assert!(t.isVersionPurge());
}

#[test]
fn an_expiry_without_a_positive_replication_decision_queues_nothing() {
    let mut oi = pending_marker();
    oi.ReplicationStatus = replication::StatusType(String::new());
    assert!(ilmExpiryReplicationTask("b", "k", &oi).is_none());
    oi.ReplicationStatus = replication::Completed.clone();
    assert!(ilmExpiryReplicationTask("b", "k", &oi).is_none(), "an already replicated marker is not queued again");
}

#[test]
fn the_expiry_options_carry_the_replication_evaluator_of_the_delete() {
    let mut opts = ObjectOptions { Versioned: true, ..Default::default() };
    assert!(opts.EvalMetadataFn.is_none());
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    withILMExpiryReplication(app, &Ctx::background(), &mut opts, "b", "k");
    assert!(opts.EvalMetadataFn.is_some(), "DeleteObject decides the replication of the expiry under the object lock");
}
