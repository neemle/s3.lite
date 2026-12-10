use super::*;

pub(super) struct InstalledTier {
    pub(super) backend: Option<Arc<RemoteTier>>,
}

#[derive(Default)]
pub(super) struct RemoteTier {
    pub(super) deleted: parking_lot::Mutex<Vec<(String, String)>>,
    pub(super) missing_read: bool,
    pub(super) missing_delete: bool,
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
