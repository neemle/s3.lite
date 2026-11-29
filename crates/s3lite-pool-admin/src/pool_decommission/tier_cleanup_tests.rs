use super::{ErasureServerPoolsPoolDecommission4, ErasureServerPoolsPoolDecommission5};
use crate::{
    ERR_TIER_NOT_FOUND, ErasureServerPools, ErasureServerPoolsPoolRebalance2, FileInfo, ObjectLayer, ObjectRef,
    TierConfigEditing, TierConfigReloading, TierLookup, XlMetaV2,
    admin_types::{TierConfig, TierCreds},
    pool_admin_test_support::{
        MOVING_BUCKET, MOVING_OBJECT, TIERED_ID, TIERED_OBJECT, configured_memory_pools, in_memory_pools,
        transition_after_listing, write_tiered_object,
    },
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::{
    cmd::{RemoteVersionID, WarmBackendGetOpts},
    ports::{
        storage::{DeleteVersionOpts, StoragePath},
        tier::WarmBackend,
    },
};
use s3lite_time::Timestamp;
use std::{collections::HashMap, sync::Arc};
use tokio::io::AsyncRead;

struct InstalledTier {
    backend: Option<Arc<RemoteTier>>,
}

#[derive(Default)]
struct RemoteTier {
    deleted: parking_lot::Mutex<Vec<(String, String)>>,
    missing_read: bool,
    missing_delete: bool,
}

s3lite_service_core::impl_hub_any!(InstalledTier);

#[async_trait::async_trait]
impl TierLookup for InstalledTier {
    fn empty(&self) -> bool {
        self.backend.is_none()
    }
    fn tier_type(&self, _: &str) -> String {
        panic!("unexpected lookup for tier type")
    }
    fn list_tiers(&self) -> Vec<TierConfig> {
        panic!("unexpected tier listing")
    }
    fn is_tier_valid(&self, name: &str) -> bool {
        name == "COLD" && self.backend.is_some()
    }
    async fn get_driver(&self, _: &Ctx, name: &str) -> Result<Arc<dyn WarmBackend>> {
        assert_eq!(name, "COLD");
        let backend = self
            .backend
            .clone()
            .ok_or_else(|| anyhow::Error::new(ERR_TIER_NOT_FOUND.clone()))?;
        Ok(backend)
    }
}

#[async_trait::async_trait]
impl TierConfigEditing for InstalledTier {
    async fn add_entry(&self, _: &Ctx, _: TierConfig, _: bool) -> Result<()> {
        panic!("unexpected tier edit")
    }
    async fn edit(&self, _: &Ctx, _: &str, _: TierCreds) -> Result<()> {
        panic!("unexpected tier edit")
    }
    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> {
        panic!("unexpected tier removal")
    }
    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> {
        panic!("unexpected tier verification")
    }
    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("unexpected tier save")
    }
}

#[async_trait::async_trait]
impl TierConfigReloading for InstalledTier {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("unexpected tier reload")
    }
    fn refreshed_at(&self) -> Timestamp {
        panic!("unexpected tier refresh time")
    }
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("unexpected tier initialization")
    }
}

#[async_trait::async_trait]
impl WarmBackend for RemoteTier {
    async fn put(&self, _: &str, _: Box<dyn AsyncRead + Unpin + Send>, _: i64) -> Result<RemoteVersionID> {
        panic!("unexpected upload to the remote tier")
    }
    async fn put_with_meta(
        &self,
        _: &str,
        _: Box<dyn AsyncRead + Unpin + Send>,
        _: i64,
        _: HashMap<String, String>,
    ) -> Result<RemoteVersionID> {
        panic!("unexpected upload to the remote tier")
    }
    async fn get_value(
        &self,
        name: &str,
        _: RemoteVersionID,
        _: WarmBackendGetOpts,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        if self.missing_read {
            return Err(crate::ObjectNotFound {
                object: name.into(),
                ..Default::default()
            }
            .into());
        }
        panic!("unexpected read from the remote tier")
    }
    async fn remove_entries(&self, name: &str, version: RemoteVersionID) -> Result<()> {
        self.deleted.lock().push((name.into(), version.0));
        if self.missing_delete {
            return Err(crate::ObjectNotFound {
                object: name.into(),
                ..Default::default()
            }
            .into());
        }
        Ok(())
    }
    async fn in_use(&self) -> Result<bool> {
        panic!("unexpected tier inspection")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn migration_leaves_a_tier_reference_when_its_remote_payload_disappears_after_listing() {
    for decommission in [true, false] {
        let ctx = Ctx::background();
        let pools = configured_memory_pools(
            2,
            &[crate::VolInfo {
                name: MOVING_BUCKET.into(),
                ..Default::default()
            }],
            |pool, index, drive| {
                if pool == 0 {
                    transition_after_listing(index, drive);
                }
            },
        );
        let backend = Arc::new(RemoteTier {
            missing_read: true,
            ..Default::default()
        });
        pools.deps.tiers.tier_config_mgr.svc_set(Some(Arc::new(InstalledTier {
            backend: Some(backend.clone()),
        })));
        if decommission {
            let bucket = crate::DecomBucketInfo {
                name: MOVING_BUCKET.into(),
                ..Default::default()
            };
            let space = pools.get_decommission_pool_space_info(0).await.unwrap();
            pools.pool_meta.write().decommission(0, space).unwrap();
            pools.pool_meta.write().queue_buckets(0, &[bucket]);
            assert!(pools.decommission_in_background(&ctx, 0).await.is_err());
            let meta = pools.pool_meta.read();
            assert_eq!(meta.pending_buckets(0).len(), 1);
            assert_eq!(
                meta.pools[0].decommission.as_ref().unwrap().items_decommission_failed,
                0
            );
        } else {
            let mut source = crate::RebalanceStats {
                participating: true,
                init_free_space: 256,
                init_capacity: 1024,
                ..Default::default()
            };
            source.info.status = crate::REBAL_STARTED;
            *pools.rebal_meta.write() = Some(crate::RebalanceMeta {
                percent_free_goal: 0.5,
                pool_stats: vec![Some(source), Some(crate::RebalanceStats::default())],
                ..Default::default()
            });
            pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();
            assert_eq!(
                pools.rebal_meta.read().as_ref().unwrap().pool_stats[0]
                    .as_ref()
                    .unwrap()
                    .num_versions,
                0
            );
        }
        let options = crate::ObjectOptions {
            version_id: TIERED_ID.into(),
            ..Default::default()
        };
        let source = pools.server_pools[0]
            .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, options.clone())
            .await
            .unwrap();
        assert!(!source.transitioned_object.name.is_empty());
        let absence = pools.server_pools[1]
            .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
            .await
            .unwrap_err();
        assert!(crate::is_err_version_not_found(&absence));
        assert!(backend.deleted.lock().is_empty());
    }
}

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
