//! A warm tier in memory, and the transition of a version of one pool into it.
use s3lite_services::cmd::TierSlot;
use crate::fixture::{BUCKET, Cluster};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, TransitionOptions};
use s3lite_services::cmd::{RemoteVersionID, WarmBackend, WarmBackendGetOpts};
use s3lite_types::cmd::ObjectInfo;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::AsyncRead;

pub const TIER: &str = "COLD";

/// What the tier answers to the removal of an object.
#[derive(Clone, Copy, Default)]
pub enum Removal {
    #[default]
    Removes,
    /// The remote object is gone already.
    ObjectGone,
    Refuses,
}

#[derive(Default)]
pub struct MemoryTier {
    objects: parking_lot::Mutex<HashMap<String, Vec<u8>>>,
    removal: parking_lot::Mutex<Removal>,
}

impl MemoryTier {
    pub fn holds(&self) -> usize {
        self.objects.lock().len()
    }

    pub fn answer_removals(&self, removal: Removal) {
        *self.removal.lock() = removal;
    }
}

#[async_trait]
impl WarmBackend for MemoryTier {
    async fn put(&self, object: &str, reader: Box<dyn AsyncRead + Unpin + Send>, length: i64) -> anyhow::Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    async fn put_with_meta(&self, object: &str, mut reader: Box<dyn AsyncRead + Unpin + Send>, _length: i64, _metadata: HashMap<String, String>) -> anyhow::Result<RemoteVersionID> {
        let mut body = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut body).await?;
        self.objects.lock().insert(object.to_string(), body);
        Ok(RemoteVersionID(String::new()))
    }

    async fn get_value(&self, object: &str, _version: RemoteVersionID, _options: WarmBackendGetOpts) -> anyhow::Result<Box<dyn AsyncRead + Unpin + Send>> {
        let Some(body) = self.objects.lock().get(object).cloned() else { return Err(s3lite_types::cmd::ObjectNotFound::default().into()) };
        Ok(Box::new(std::io::Cursor::new(body)))
    }

    async fn remove_entries(&self, object: &str, _version: RemoteVersionID) -> anyhow::Result<()> {
        let removal = *self.removal.lock();
        match removal {
            Removal::Removes => {
                self.objects.lock().remove(object);
                Ok(())
            }
            Removal::ObjectGone => Err(s3lite_types::cmd::ObjectNotFound::default().into()),
            Removal::Refuses => Err(anyhow::anyhow!("the tier refuses the removal")),
        }
    }

    async fn in_use(&self) -> anyhow::Result<bool> {
        Ok(!self.objects.lock().is_empty())
    }
}

/// Registers the tier of the node and returns it.
pub fn register_tier(cluster: &Cluster) -> Arc<MemoryTier> {
    let tier = Arc::new(MemoryTier::default());
    let driver: Arc<dyn WarmBackend> = tier.clone();
    cluster.server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().insert(TIER.to_string(), driver);
    tier
}

/// Moves the copy of the version in one pool to the tier.
pub async fn transition_in(cluster: &Cluster, pool: usize, object: &str, written: &ObjectInfo) {
    let options = ObjectOptions {
        version_id: written.version_id.clone(),
        versioned: true,
        m_time: written.mod_time,
        transition: TransitionOptions { tier: TIER.to_string(), e_tag: written.e_tag.clone(), ..Default::default() },
        ..Default::default()
    };
    cluster.pools().server_pools[pool].transition_object(&Ctx::background(), BUCKET, object, options).await.expect("transition");
    assert_eq!(cluster.get_in(pool, object, &written.version_id).await.expect("copy").transitioned_object.status, "complete");
}
