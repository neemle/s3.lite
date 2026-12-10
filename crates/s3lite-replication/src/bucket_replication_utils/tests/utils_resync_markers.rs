use super::*;

#[tokio::test]
async fn a_marker_resync_uses_current_rules_and_only_admits_matching_configured_targets() {
    use crate::bucket_replication::{ReplicationConfigResync, object_needs_resync_for_arn};
    use crate::admin_types::{BucketTarget, BucketTargets};
    use std::collections::HashMap;

    const PRIMARY: &str = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive-a";
    const NO_MARKERS: &str = "arn:s3lite:replication::22222222-2222-4222-8222-222222222222:archive-b";
    const NO_RULE: &str = "arn:s3lite:replication::33333333-3333-4333-8333-333333333333:archive-c";
    let xml = format!(r#"<ReplicationConfiguration>
        <Rule><ID>primary</ID><Priority>2</Priority><Status>Enabled</Status><Filter><Prefix>daily/</Prefix></Filter>
          <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>
          <DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>
          <Destination><Bucket>{PRIMARY}</Bucket></Destination>
        </Rule>
        <Rule><ID>other</ID><Priority>1</Priority><Status>Enabled</Status><Filter><Prefix>daily/</Prefix></Filter>
          <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>
          <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>
          <Destination><Bucket>{NO_MARKERS}</Bucket></Destination>
        </Rule>
    </ReplicationConfiguration>"#);
    let cutoff = Timestamp::from_secs_nanos(200, 0);
    let remotes = BucketTargets {
        targets: [PRIMARY, NO_MARKERS, NO_RULE].into_iter().map(|arn| BucketTarget {
            arn: arn.into(),
            reset_id: "reset-june".into(),
            reset_before_date: cutoff,
            ..Default::default()
        }).collect(),
    };
    let configuration = ReplicationConfig {
        config: Some(replication::parse_config(&mut xml.as_bytes()).unwrap()),
        remotes: Some(remotes),
    };
    let mut recorded = ReplicateDecision::default();
    recorded.set(new_replicate_target_decision(PRIMARY, false, false));
    let statuses = HashMap::from([(PRIMARY.into(), replication::COMPLETED.clone())]);
    let app = Box::leak(Box::new(AppState::new()));
    let mut marker = ObjectInfo {
        bucket: "archive".into(),
        name: "daily/report.csv".into(),
        version_id: "00000000-0000-0000-0000-000000000001".into(),
        delete_marker: true,
        mod_time: Timestamp::from_secs_nanos(199, 0),
        ..Default::default()
    };
    let decision = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    let targets = decision.targets.as_ref().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[PRIMARY].reset_id, "reset-june");
    assert_eq!(targets[PRIMARY].reset_before_date, cutoff);
    let info = ReplicateObjectInfo { existing_obj_resync: decision, ..Default::default() };
    assert!(object_needs_resync_for_arn(&info, PRIMARY));
    assert!(!object_needs_resync_for_arn(&info, NO_MARKERS));
    assert!(!object_needs_resync_for_arn(&info, NO_RULE));

    marker.mod_time = cutoff;
    let decision = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    assert!(!decision.must_resync_target(PRIMARY), "the cutoff itself is outside the reset");
    marker.name = "weekly/report.csv".into();
    assert!(configuration.resync_with_state(app, &marker, &recorded, &statuses).await.empty());

    marker.delete_marker = false;
    let not_scheduled = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    assert!(not_scheduled.targets.unwrap().is_empty());
}

#[tokio::test]
async fn a_configuration_that_never_resolved_its_targets_admits_no_resync_target() {
    use crate::bucket_replication::ReplicationConfigResync;
    use std::collections::HashMap;

    const PRIMARY: &str = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive-a";
    let xml = format!(r#"<ReplicationConfiguration>
        <Rule><ID>primary</ID><Priority>2</Priority><Status>Enabled</Status><Filter><Prefix>daily/</Prefix></Filter>
          <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>
          <DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>
          <Destination><Bucket>{PRIMARY}</Bucket></Destination>
        </Rule>
    </ReplicationConfiguration>"#);
    let app = Box::leak(Box::new(AppState::new()));
    let configuration = ReplicationConfig {
        config: Some(replication::parse_config(&mut xml.as_bytes()).unwrap()),
        remotes: None,
    };
    let mut recorded = ReplicateDecision::default();
    recorded.set(new_replicate_target_decision(PRIMARY, true, false));
    let marker = ObjectInfo {
        bucket: "archive".into(),
        name: "daily/report.csv".into(),
        version_id: "00000000-0000-0000-0000-000000000001".into(),
        delete_marker: true,
        mod_time: Timestamp::from_secs_nanos(199, 0),
        ..Default::default()
    };
    let statuses = HashMap::new();

    let decision = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    assert_eq!(decision.targets.as_ref().unwrap().len(), 0,
        "a rule that matches the marker admits no target while the configuration has none");
    assert!(!decision.must_resync() && !decision.must_resync_target(PRIMARY));
    assert!(!decision.empty(), "the question was answered, the answer simply names no target");

    let without_state = configuration.resync(&marker, &recorded, &statuses);
    assert_eq!(without_state.targets.as_ref().unwrap().len(), 0,
        "the same decision is taken without the application state");
}

#[test]
fn pending_lifecycle_expiry_projects_marker_replication_and_version_purge_separately() {
    use crate::bucket_replication::ilm_expiry_replication_task;

    let stamp = Timestamp::from_secs_nanos(777, 9);
    let version = "00000000-0000-0000-0000-000000000007";
    let mut result = ObjectInfo {
        bucket: "result-bucket".into(),
        name: "result-key".into(),
        delete_marker: true,
        version_id: version.into(),
        mod_time: stamp,
        ..Default::default()
    };
    assert!(ilm_expiry_replication_task("archive", "reports/daily", &result).is_none());

    result.replication_status = replication::PENDING.clone();
    result.replication_status_internal = "target=PENDING;".into();
    let created = ilm_expiry_replication_task("archive", "reports/daily", &result).unwrap();
    assert_eq!((created.bucket.as_str(), created.deleted_object.object_name.as_str()), ("archive", "reports/daily"));
    assert_eq!(created.event_type, "replicate:ilm:delete");
    assert!(created.deleted_object.delete_marker);
    assert!(created.deleted_object.version_id.is_empty());
    assert_eq!(created.deleted_object.delete_marker_version_id, version);
    assert_eq!(created.deleted_object.delete_marker_m_time.time, Some(stamp));
    assert_eq!(created.deleted_object.replication_state.targets["target"], *replication::PENDING);
    assert!(!created.is_version_purge());

    result.replication_status = replication::COMPLETED.clone();
    result.version_purge_status = replication::VERSION_PURGE_PENDING.clone();
    result.version_purge_status_internal = "target=PENDING;".into();
    let purge = ilm_expiry_replication_task("archive", "reports/daily", &result).unwrap();
    assert_eq!(purge.deleted_object.version_id, version);
    assert!(purge.deleted_object.delete_marker_version_id.is_empty());
    assert!(purge.deleted_object.delete_marker && purge.is_version_purge());
    assert_eq!(purge.deleted_object.replication_state.purge_targets["target"], *replication::VERSION_PURGE_PENDING);

    result.delete_marker = false;
    let removed = ilm_expiry_replication_task("archive", "reports/daily", &result).unwrap();
    assert!(!removed.deleted_object.delete_marker);
    assert_eq!(removed.deleted_object.version_id, version);
    assert!(removed.is_version_purge());
}
