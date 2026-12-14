use super::*;

/// The same rule of `BUCKET` with the replication of existing objects switched off: it still selects the
/// version for a new write, but it refuses a version that was written before the rule existed.
fn existing_off() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule {
            id: "reports".into(),
            status: replication::ENABLED.into(),
            priority: 1,
            delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() },
            delete_replication: replication::DeleteReplication { status: replication::ENABLED.into() },
            existing_object_replication: replication::ExistingObjectReplication { status: replication::DISABLED.into() },
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() },
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[tokio::test]
async fn a_version_written_before_a_rule_that_refuses_existing_objects_is_reported_but_never_queued() {
    let node = heal_with(BucketConfigs::with_replication(BUCKET, existing_off()));
    let rcfg = ReplicationConfig { config: Some(existing_off()), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }], ..Default::default() }) };
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("", ""), rcfg, 0).await;
    assert!(info.dsc.replicate_any(), "the rule of the bucket does select this version for a write");
    assert!(!info.existing_obj_resync.must_resync(), "and refuses it as an existing object, because the rule says so");
    assert!(info.event_type.is_empty(), "so the heal has no event to report for it");
    node.nothing_is_queued().await;
}
