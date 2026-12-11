use super::*;

const FREE_ID: &str = "ee6bbf5c-8627-4773-86de-222ed67c29b9";

async fn record_freed_transition(pools: &ErasureServerPools, ctx: &Ctx) -> FileInfo {
    let stored = write_tiered_object(pools, ctx).await;
    let mut removal = FileInfo {
        version_id: stored.version_id.clone(),
        ..Default::default()
    };
    removal.set_tier_free_version_id(FREE_ID);
    let mut metadata = XlMetaV2::default();
    metadata.add_version(stored.clone()).unwrap();
    metadata.delete_version(removal.clone()).unwrap();
    let bytes = metadata.append_to(Vec::new()).unwrap();
    let disks = pools.server_pools[0].sets[0].get_disks();
    for disk in disks.iter().flatten() {
        let options = DeleteVersionOpts {
            force_del_marker: false,
            opts: Default::default(),
        };
        disk.delete_version(
            ctx,
            StoragePath::new(MOVING_BUCKET, TIERED_OBJECT),
            removal.clone(),
            options,
        )
        .await
        .unwrap();
        disk.write_all(
            ctx,
            MOVING_BUCKET.into(),
            format!("{TIERED_OBJECT}/xl.meta"),
            bytes.clone(),
        )
        .await
        .unwrap();
    }
    let mut free = FileInfo {
        version_id: FREE_ID.into(),
        deleted: true,
        ..stored
    };
    free.set_tier_free_version();
    free
}

#[tokio::test]
async fn a_missing_remote_tier_keeps_the_free_record_until_its_payload_can_be_removed() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let free = record_freed_transition(&pools, &ctx).await;
    let object = ObjectRef::new(MOVING_BUCKET, TIERED_OBJECT);
    pools
        .deps
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(InstalledTier { backend: None })));
    let failure = pools
        .remove_free_versions(&ctx, object, std::slice::from_ref(&free))
        .await
        .unwrap_err();
    assert!(failure.to_string().contains("configure tier COLD again"));
    assert_eq!(
        pools
            .read_tier_history(&ctx, MOVING_BUCKET, TIERED_OBJECT)
            .await
            .unwrap()
            .free
            .len(),
        4
    );

    let backend = Arc::new(RemoteTier::default());
    pools.deps.tiers.tier_config_mgr.svc_set(Some(Arc::new(InstalledTier {
        backend: Some(backend.clone()),
    })));
    pools
        .remove_free_versions(&ctx, object, std::slice::from_ref(&free))
        .await
        .unwrap();
    pools
        .remove_free_versions(&ctx, object, std::slice::from_ref(&free))
        .await
        .unwrap();
    assert_eq!(
        &*backend.deleted.lock(),
        &[(free.transitioned_obj_name, free.transition_version_id)]
    );
    assert!(
        pools
            .read_tier_history(&ctx, MOVING_BUCKET, TIERED_OBJECT)
            .await
            .unwrap()
            .free
            .is_empty()
    );
}

#[tokio::test]
async fn an_already_absent_remote_payload_does_not_leave_a_free_record_queued() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let free = record_freed_transition(&pools, &ctx).await;
    let backend = Arc::new(RemoteTier { missing_delete: true, ..Default::default() });
    pools.deps.tiers.tier_config_mgr.svc_set(Some(Arc::new(InstalledTier {
        backend: Some(backend.clone()),
    })));

    pools.remove_free_version(&ctx, ObjectRef::new(MOVING_BUCKET, TIERED_OBJECT), &free).await.unwrap();

    assert_eq!(&*backend.deleted.lock(), &[(free.transitioned_obj_name, free.transition_version_id)]);
    let history = pools.read_tier_history(&ctx, MOVING_BUCKET, TIERED_OBJECT).await.unwrap();
    assert!(history.free.is_empty());
}

#[tokio::test]
async fn a_migration_cannot_remove_a_tier_payload_still_referenced_by_a_version() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let free = record_freed_transition(&pools, &ctx).await;
    let live = FileInfo {
        version_id: TIERED_ID.into(),
        deleted: false,
        metadata: HashMap::new(),
        ..free.clone()
    };
    for disk in pools.server_pools[1].sets[0].get_disks().iter().flatten() {
        disk.write_metadata(
            &ctx,
            String::new(),
            StoragePath::new(MOVING_BUCKET, TIERED_OBJECT),
            live.clone(),
        )
        .await
        .unwrap();
    }
    let object = ObjectRef::new(MOVING_BUCKET, TIERED_OBJECT);
    let error = pools.remove_free_version(&ctx, object, &free).await.unwrap_err();
    assert!(error.to_string().contains("unable to remove the remote object"));
    assert!(error.to_string().contains(&live.transitioned_obj_name));
}
