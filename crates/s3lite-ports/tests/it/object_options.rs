//! The option structs of the object layer and the helper logic they carry.
use crate::common::*;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_ports::cmd::engine_vocab::{
    deleteAllMatch, deleteAllResult, deleteAllVersionID, objectLockState, MarkDelete, NoOp, Purge, SRBucketDeleteOp,
};
use s3lite_ports::cmd::object_api_interface::{
    evalMetadataFnSync, BucketOptions, DeleteBucketOptions, ExpirationOptions, MakeBucketOptions, ObjectOptions,
    TransitionOptions, WalkOptions, WalkVersionsSortAsc, WalkVersionsSortDesc,
};
use s3lite_types::reloc::replication::{newReplicateTargetDecision, ReplicateDecision};
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3lite_gostd::prelude::GoTime;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use std::sync::Arc;

const ARN: &str = "arn:minio:replication::id:dest";
const VID: &str = "7f1c9a0e-0000-4000-8000-000000000001";

fn decision(replicate: bool) -> ReplicateDecision {
    let mut d = ReplicateDecision::default();
    d.Set(newReplicateTargetDecision(ARN, replicate, false));
    d
}

#[test]
fn set_replica_status_records_status_and_a_timestamp() {
    let mut o = ObjectOptions::default();
    assert!(o.DeleteReplication.ReplicaTimeStamp.IsZero());
    o.SetReplicaStatus(replication::Replica.clone());
    assert_eq!(o.DeleteReplication.ReplicaStatus, *replication::Replica);
    assert!(!o.DeleteReplication.ReplicaTimeStamp.IsZero(), "the timestamp is set together with the status");
}

#[test]
fn a_delete_without_version_id_marks_the_delete_marker_pending() {
    let mut o = ObjectOptions::default();
    o.SetDeleteReplicationState(decision(true), "");
    // no version id: the delete marker is what replicates
    assert_eq!(o.DeleteReplication.ReplicationStatusInternal, format!("{ARN}=PENDING;"));
    assert!(o.DeleteReplication.Targets.contains_key(ARN));
    assert_eq!(o.DeleteReplication.VersionPurgeStatusInternal, "");
    assert_eq!(o.DeleteMarkerReplicationStatus(), *replication::Pending);
    assert!(o.VersionPurgeStatus().Empty());
}

#[test]
fn a_delete_of_a_version_marks_the_purge_pending() {
    let mut o = ObjectOptions { VersionID: VID.to_string(), ..Default::default() };
    o.SetDeleteReplicationState(decision(true), VID);
    assert_eq!(o.DeleteReplication.VersionPurgeStatusInternal, format!("{ARN}=PENDING;"));
    assert!(o.DeleteReplication.PurgeTargets.contains_key(ARN));
    assert_eq!(o.DeleteReplication.ReplicationStatusInternal, "");
    assert!(!o.VersionPurgeStatus().Empty());
}

#[test]
fn a_target_that_does_not_replicate_leaves_the_state_empty() {
    let mut o = ObjectOptions::default();
    o.SetDeleteReplicationState(decision(false), "");
    assert_eq!(o.DeleteReplication.ReplicationStatusInternal, "");
    assert!(o.DeleteMarkerReplicationStatus().Empty());
}

#[test]
fn put_replication_state_reads_the_reserved_status_header_only() {
    let mut o = ObjectOptions::default();
    assert_eq!(o.PutReplicationState().ReplicationStatusInternal, "", "no header, no state");
    o.UserDefined.insert("x-amz-meta-other".to_string(), "v".to_string());
    assert_eq!(o.PutReplicationState().ReplicationStatusInternal, "");
    let key = format!("{}replication-status", s3lite_types::reloc::reserved::ReservedMetadataPrefixLower);
    o.UserDefined.insert(key, format!("{ARN}=COMPLETED;"));
    let st = o.PutReplicationState();
    assert_eq!(st.ReplicationStatusInternal, format!("{ARN}=COMPLETED;"));
    assert!(st.Targets.contains_key(ARN));
}

#[test]
fn version_purge_is_physical_removal_of_one_real_version() {
    let base = ObjectOptions { VersionID: VID.to_string(), ..Default::default() };
    assert!(base.isVersionPurge(), "a real version id without replication state is a purge");
    let variants = vec![
        ObjectOptions::default(),
        ObjectOptions { VersionID: nullVersionID.to_string(), ..Default::default() },
        ObjectOptions { VersionID: "not-a-uuid".to_string(), ..Default::default() },
        ObjectOptions { VersionID: "00000000-0000-0000-0000-000000000000".to_string(), ..Default::default() },
        ObjectOptions { VersionID: VID.to_string(), DeleteMarker: true, ..Default::default() },
        ObjectOptions { VersionID: VID.to_string(), DeletePrefix: true, ..Default::default() },
        ObjectOptions { VersionID: VID.to_string(), DataMovement: true, ..Default::default() },
        ObjectOptions { VersionID: VID.to_string(), InclFreeVersions: true, ..Default::default() },
        ObjectOptions {
            VersionID: VID.to_string(),
            Expiration: ExpirationOptions { Expire: true, ..Default::default() },
            ..Default::default()
        },
        ObjectOptions {
            VersionID: VID.to_string(),
            Transition: TransitionOptions { Tier: "COLD".to_string(), ..Default::default() },
            ..Default::default()
        },
    ];
    for (i, not_a_purge) in variants.iter().enumerate() {
        assert!(!not_a_purge.isVersionPurge(), "variant {i}");
    }
    // a pending replication of the version makes the delete an update of the replication state, not a purge
    let mut pending = base.clone();
    pending.DeleteReplication.VersionPurgeStatusInternal = format!("{ARN}=PENDING;");
    assert!(!pending.isVersionPurge());
    let mut dm_pending = base.clone();
    dm_pending.DeleteReplication.ReplicationStatusInternal = format!("{ARN}=PENDING;");
    assert!(!dm_pending.isVersionPurge());
}

fn expiry_purge() -> ObjectOptions {
    ObjectOptions { DeleteAllVersions: true, Expiration: ExpirationOptions { Expire: true, ..Default::default() }, ..Default::default() }
}

fn reason(o: ObjectOptions) -> String {
    o.deleteAllInvalid().unwrap_err().to_string()
}

#[test]
fn delete_all_versions_options_are_validated_one_rule_at_a_time() {
    assert!(expiry_purge().deleteAllInvalid().is_ok());
    assert!(reason(ObjectOptions::default()).contains("only a purge of all versions"));

    let mut o = expiry_purge();
    o.DeletePrefix = true;
    assert!(reason(o).contains("not a prefix delete"));
    let mut o = expiry_purge();
    o.DeletePrefixObject = true;
    assert!(reason(o).contains("not a prefix delete"));
    let mut o = expiry_purge();
    o.VersionID = "v".to_string();
    assert!(reason(o).contains("no single version"));
    let mut o = expiry_purge();
    o.DataMovement = true;
    assert!(reason(o).contains("moves no data"));
    for set in [
        (|o: &mut ObjectOptions| o.DeleteMarker = true) as fn(&mut ObjectOptions),
        |o| o.Versioned = true,
        |o| o.VersionSuspended = true,
    ] {
        let mut o = expiry_purge();
        set(&mut o);
        assert!(reason(o).contains("no delete marker"));
    }
    for set in [
        (|o: &mut ObjectOptions| o.ReplicationRequest = true) as fn(&mut ObjectOptions),
        |o| o.Expiration.CheckedAllPools = true,
        |o| o.Transition.Tier = "T".to_string(),
        |o| o.InclFreeVersions = true,
    ] {
        let mut o = expiry_purge();
        set(&mut o);
        assert!(reason(o).contains("options of other deletes"));
    }
    // exactly one approval: either the ILM expiry or a batch match
    let mut o = expiry_purge();
    o.Expiration.Expire = false;
    assert!(reason(o).contains("exactly one approval"));
    let mut o = expiry_purge();
    o.DeleteAllLatest = Some(Arc::new(deleteAllMatch::default()));
    assert!(reason(o).contains("exactly one approval"));
    // a batch purge must come with its authorizer, and only a batch purge
    let batch_without_authorizer = ObjectOptions {
        DeleteAllVersions: true,
        DeleteAllLatest: Some(Arc::new(deleteAllMatch::default())),
        ..Default::default()
    };
    assert!(reason(batch_without_authorizer).contains("authorizes the versions it deletes"));
}

#[test]
fn transition_options_are_zero_only_when_every_field_is() {
    assert!(TransitionOptions::default().isZero());
    let setters: Vec<Box<dyn Fn(&mut TransitionOptions)>> = vec![
        Box::new(|t| t.Status = "complete".to_string()),
        Box::new(|t| t.Tier = "COLD".to_string()),
        Box::new(|t| t.ETag = "e".to_string()),
        Box::new(|t| t.ExpireRestored = true),
        Box::new(|t| t.restoreDate = "d".to_string()),
        Box::new(|t| t.RestoreExpiry = s3lite_kernel::domain::kernel::gotime::Now()),
        Box::new(|t| t.RestoreRequest = Some(Arc::new(Default::default()))),
        Box::new(|t| t.attempt = Some(Arc::new(Default::default()))),
    ];
    for (i, f) in setters.iter().enumerate() {
        let mut t = TransitionOptions::default();
        f(&mut t);
        assert!(!t.isZero(), "setter {i}");
    }
}

#[tokio::test]
async fn a_synchronous_metadata_evaluation_becomes_an_async_callback() {
    let f = evalMetadataFnSync(|oi, err| {
        oi.Size += 1;
        (ReplicateDecision::default(), err)
    });
    let (oi, dsc, err) = f(ObjectInfo { Size: 41, ..Default::default() }, None).await;
    assert_eq!(oi.Size, 42, "the evaluation may update the object info, which is handed back");
    assert!(!dsc.ReplicateAny());
    assert!(err.is_none());
    let (_, _, err) = f(ObjectInfo::default(), Some(anyhow::anyhow!("boom"))).await;
    assert_eq!(err.unwrap().to_string(), "boom");
    let mut o = ObjectOptions::default();
    assert!(o.EvalMetadataFn.is_none());
    o.SetEvalMetadataFn(f);
    assert!(o.EvalMetadataFn.is_some());
}

#[test]
fn delete_all_match_compares_null_version_and_mod_time() {
    use s3lite_kernel::domain::kernel::gotime;
    let t = gotime::Now();
    let m = deleteAllMatch { VersionID: String::new(), ModTime: t };
    let null_fi = FileInfo { VersionID: nullVersionID.to_string(), ModTime: t, ..Default::default() };
    assert!(m.matches(&null_fi), "the empty id and the literal null version are the same version");
    let empty_fi = FileInfo { VersionID: String::new(), ModTime: t, ..Default::default() };
    assert!(m.matches(&empty_fi));
    let other_version = FileInfo { VersionID: "v2".to_string(), ModTime: t, ..Default::default() };
    assert!(!m.matches(&other_version));
    let other_time = FileInfo { VersionID: String::new(), ModTime: gotime::Time::default(), ..Default::default() };
    assert!(!m.matches(&other_time));
    assert_eq!(deleteAllVersionID(""), nullVersionID);
    assert_eq!(deleteAllVersionID("abc"), "abc");
    let r = deleteAllResult::default();
    assert_eq!((r.Removed, r.Markers, r.Started, r.Complete), (0, 0, false, false));
}

#[test]
fn site_replication_bucket_delete_ops() {
    assert!(SRBucketDeleteOp::default().Empty());
    assert!(NoOp.Empty(), "NoOp means no action, so it counts as unset");
    assert!(!MarkDelete.Empty());
    assert!(!Purge.Empty());
    assert_eq!((&*MarkDelete.0, &*Purge.0, &*NoOp.0), ("MarkDelete", "Purge", "NoOp"));
    // the op serializes as a bare string (serde transparent), as in the Go JSON
    assert_eq!(serde_json::to_string(&MarkDelete).unwrap(), "\"MarkDelete\"");
    let back: SRBucketDeleteOp = serde_json::from_str("\"Purge\"").unwrap();
    assert_eq!(back, Purge);
    let opts = DeleteBucketOptions { SRDeleteOp: MarkDelete, Force: true, ..Default::default() };
    assert!(opts.Force && !opts.SRDeleteOp.Empty());
}

#[test]
fn defaults_of_the_option_structs() {
    let s = objectLockState::default();
    assert!(s.mode.is_empty() && s.retainUntil.is_empty() && s.legalHold.is_empty());
    assert_eq!((WalkVersionsSortAsc, WalkVersionsSortDesc), (0, 1));
    let w = WalkOptions::default();
    assert_eq!((w.Limit, w.LatestOnly, w.VersionsSort), (0, false, WalkVersionsSortAsc));
    assert!(w.Filter.is_none());
    let m = MakeBucketOptions::default();
    assert!(!m.LockEnabled && !m.VersioningEnabled && !m.ForceCreate);
    let b = BucketOptions::default();
    assert!(!b.Deleted && !b.Cached && !b.NoMetadata);
}
