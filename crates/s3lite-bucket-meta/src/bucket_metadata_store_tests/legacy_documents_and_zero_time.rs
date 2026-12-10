use super::*;

#[tokio::test]
async fn typed_readers_preserve_document_timestamps_and_distinguish_absent_documents() {
    use crate::{BucketConfigDocuments, BucketConfigRules, BucketReplicationSources};

    let bucket = "configured-bucket";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata {
        created: at,
        policy_config_json: br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::configured-bucket/*"}]}"#.to_vec(),
        tagging_config_xml: br#"<Tagging><TagSet><Tag><Key>color</Key><Value>blue</Value></Tag></TagSet></Tagging>"#.to_vec(),
        encryption_config_xml: br#"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#.to_vec(),
        object_lock_config_xml: br#"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#.to_vec(),
        lifecycle_config_xml: br#"<LifecycleConfiguration><Rule><ID>expiry</ID><Status>Enabled</Status><Expiration><Days>2</Days></Expiration></Rule></LifecycleConfiguration>"#.to_vec(),
        ..Default::default()
    }));
    let sys = Arc::new(sys_with_store(store.clone()));
    let docs: &dyn BucketConfigDocuments = sys.as_ref();
    let rules: &dyn BucketConfigRules = sys.as_ref();
    let sources: &dyn BucketReplicationSources = sys.as_ref();
    let ctx = Ctx::background();
    let registries = targets::install(&sys);
    assert!(
        sources
            .get_bucket_targets_config(bucket)
            .await
            .unwrap()
            .targets
            .is_empty()
    );
    assert_eq!(*registries.replications.lock().unwrap(), [at]);
    assert_eq!(docs.get_bucket_policy(bucket).await.unwrap().1, at);
    assert_eq!(docs.get_tagging_config(bucket).await.unwrap().1, at);
    assert_eq!(docs.get_sse_config(bucket).await.unwrap().0.algo().0, "AES256");
    assert!(rules.get_object_lock_config(bucket).await.unwrap().0.enabled());
    assert_eq!(
        rules.get_lifecycle_config(bucket).await.unwrap().0.rules[0].id,
        "expiry"
    );
    assert!(
        sources
            .get_bucket_targets_config(bucket)
            .await
            .unwrap()
            .targets
            .is_empty()
    );
    assert_eq!(*registries.replications.lock().unwrap(), [at]);
    assert!(sources.get_replication_config(&ctx, bucket).await.is_err());

    let slot = &sys.app.buckets.bucket_metadata_sys;
    slot.svc_set(Some(sys.clone()));
    let lock = crate::new_bucket_object_lock_sys_over(slot);
    assert!(lock.get_value(bucket).await.unwrap().lock_enabled);
    let encryption = crate::new_bucket_sse_config_sys(slot);
    assert_eq!(encryption.get_value(bucket).await.unwrap().unwrap().algo().0, "AES256");
    let policy = crate::new_policy_sys_over(slot);
    let policy: &dyn crate::BucketPolicyQueries = &policy;
    let mut args = s3lite_policy::domain::policy::BucketPolicyArgs {
        bucket_name: bucket.into(),
        action: s3lite_policy::domain::policy::GET_OBJECT_ACTION,
        object_name: "published.txt".into(),
        ..Default::default()
    };
    assert!(policy.is_allowed(args.clone()).await);

    let empty = "unconfigured-bucket";
    sys.set(
        empty,
        BucketMetadata {
            name: empty.into(),
            ..Default::default()
        },
    );
    assert!(docs.get_bucket_policy(empty).await.is_err());
    assert!(docs.get_tagging_config(empty).await.is_err());
    assert!(docs.get_sse_config(empty).await.is_err());
    assert!(docs.get_cors_config_xml(empty).await.is_err());
    assert!(!lock.get_value(empty).await.unwrap().lock_enabled);
    assert!(rules.get_lifecycle_config(empty).await.is_err());
    assert!(rules.get_notification_config(empty).await.unwrap().is_none());
    assert!(rules.get_versioning_config(empty).await.unwrap().0.is_none());
    args.bucket_name = empty.into();
    assert!(!policy.is_allowed(args.clone()).await);
    args.is_owner = true;
    assert!(policy.is_allowed(args.clone()).await);
    args.bucket_name = "offline-bucket".into();
    args.is_owner = false;
    assert!(!policy.is_allowed(args).await);
    assert!(lock.get_value("offline-bucket").await.is_err());
}

#[tokio::test]
async fn removing_expiry_persists_the_remaining_transition_rules() {
    use crate::BucketConfigUpdates;

    let bucket = "merged-lifecycle";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let xml = br#"<LifecycleConfiguration><Rule><ID>retire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule><Rule><ID>archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Transition><Days>10</Days><StorageClass>cold</StorageClass></Transition></Rule></LifecycleConfiguration>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            lifecycle_config_xml: xml,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let writer: &dyn BucketConfigUpdates = &sys;
    writer
        .update_expiry_lc_config(&Ctx::background(), bucket, None, at)
        .await
        .unwrap();
    let lifecycle = sys.get_lifecycle_config(bucket).await.unwrap().0;
    assert_eq!(lifecycle.expiry_updated_at, Some(at));
    assert_eq!(lifecycle.rules.len(), 1);
    assert_eq!(lifecycle.rules[0].id, "archive");
    assert_eq!(
        *store.events.lock().unwrap(),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );
}

#[tokio::test]
async fn published_configuration_is_rechecked_against_physical_bucket_deletion() {
    use crate::{BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore};
    use std::sync::atomic::Ordering;

    let bucket = "removed-bucket";
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    let sys = Arc::new(sys_with_store(store.clone()));
    let ctx = Ctx::background();
    let port: &dyn BucketMetadataStore = sys.as_ref();
    let lifecycle: &dyn BucketMetadataRefresh = sys.as_ref();
    let registry: &dyn BucketMetadataRegistry = sys.as_ref();
    assert!(!registry.initialized());
    port.set(
        bucket,
        BucketMetadata {
            name: bucket.into(),
            ..Default::default()
        },
    );
    let mut metadata = port.get_value(bucket).0;
    let obj_api: Arc<dyn ObjectLayer> = store.clone();
    store.missing_bucket.store(true, Ordering::Relaxed);
    assert!(port.save_metadata(&ctx, &obj_api, &mut metadata).await.is_err());
    assert_eq!(*store.events.lock().unwrap(), ["get_bucket_info"]);
    assert_eq!(registry.count(), 1);
    lifecycle.reset();
    assert_eq!(registry.count(), 0);
    assert!(port.get_value(bucket).1.is_err());
    assert!(sys.object_layer_for(sys.sys.meta()).err().is_some());
}

#[tokio::test]
async fn unreadable_legacy_cors_is_reported_alongside_the_other_cached_documents() {
    use crate::BucketConfigDocuments;

    let bucket = "legacy-cors";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let cors = br#"<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>TRACE</AllowedMethod></CORSRule></CORSConfiguration>"#;
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            cors_config_xml: cors.to_vec(),
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let docs: &dyn BucketConfigDocuments = &sys;
    let error = docs.get_cors_config_xml(bucket).await.unwrap_err();
    assert_eq!(
        docs.get_resident_cors_config(bucket).unwrap_err().to_string(),
        error.to_string()
    );
    assert_eq!(sys.created_at(bucket).await.unwrap(), at);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
    let (system, found) = sys.get_value(sys.sys.meta());
    assert!(found.is_err());
    assert_eq!(system.name, sys.sys.meta());
}

#[tokio::test]
async fn reloaded_replication_config_publishes_targets_only_on_the_first_read() {
    let bucket = "replicated-bucket";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let replication = br#"<ReplicationConfiguration><Rule><ID>public-replica</ID><Status>Enabled</Status><Priority>1</Priority><Filter><Prefix>public/</Prefix></Filter><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:aws:s3:::replica</Bucket></Destination></Rule></ReplicationConfiguration>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            replication_config_xml: replication,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let registries = targets::install(&sys);
    let ctx = Ctx::background();
    for _ in 0..2 {
        let (rule, updated) = sys.get_replication_config(&ctx, bucket).await.unwrap();
        assert_eq!(rule.rules[0].id, "public-replica");
        assert_eq!(updated, at);
    }
    assert_eq!(*registries.replications.lock().unwrap(), [at]);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
}

#[tokio::test]
async fn legacy_zero_time_is_replaced_by_local_time_and_update_only_documents_cannot_be_deleted() {
    let bucket = "replication-order";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let tags = br#"<Tagging><TagSet><Tag><Key>replicated</Key><Value>yes</Value></Tag></TagSet></Tagging>"#.to_vec();
    let mut change = BucketConfigChange::new(bucket, BUCKET_TAGGING_CONFIG, tags.clone());
    change.source_time = Some(Timestamp::default());
    let ctx = Ctx::background();
    let (updated, error) = sys.update_and_parse_metadata(&ctx, change).await;
    assert!(error.is_none());
    assert!(updated.changed);
    assert!(updated.updated_at > at);
    assert_eq!(sys.get_value(bucket).0.tagging_config_xml, tags);
    assert_eq!(
        *store.events.lock().unwrap(),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );

    assert!(
        sys.delete(&ctx, bucket, crate::BUCKET_VERSIONING_CONFIG)
            .await
            .unwrap()
            .is_zero()
    );
    assert_eq!(
        store.events.lock().unwrap().len(),
        5,
        "ignored delete does not lock or write"
    );
    let xml = br#"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"#.to_vec();
    let updated = sys
        .update(&ctx, bucket, crate::BUCKET_VERSIONING_CONFIG, xml.clone())
        .await
        .unwrap();
    assert!(updated > at);
    assert_eq!(sys.get_value(bucket).0.versioning_config_xml, xml);
}
