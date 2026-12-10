use super::EXITS;
use anyhow::{Error, anyhow};
use crate::internal::logger;
use crate::cmd::{AppState, FormatInitError, FormatPool, connect_load_init_formats, log_format_wait, offline_drives_error, print_endpoint_error, wait_for_format_erasure};
use std::sync::Arc;
use std::time::{Duration, Instant};
use s3lite_types::cmd::{Endpoint, Endpoints, StorageError};
use s3lite_types::domain::types::{ErasureError, PeerError, RequestError};
use s3lite_erasure::cmd::FormatErasureV3;
use std::collections::HashMap;
use std::path::PathBuf;
use crate::prepare_storage::prepare_storage_tests::dirs::Dirs;
use crate::prepare_storage::prepare_storage_tests::node::Node;

/// From now on a fatal log of this thread is recorded instead of ending the process.
fn catch_exits() {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| *logger::EXIT_FUNC.write() = Arc::new(|code| EXITS.with(|exits| exits.borrow_mut().push(code))));
    EXITS.with(|exits| exits.borrow_mut().clear());
}

fn exits() -> Vec<i32> {
    EXITS.with(|exits| exits.borrow().clone())
}

pub(super) fn read_all(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths.iter().map(|path| std::fs::read(path).expect("a file")).collect()
}

// ----------------------------------------------------------------------------- what is reported about an endpoint

fn counts(app: &AppState, endpoint: &Endpoint) -> HashMap<String, i64> {
    app.cells.rt.print_endpoint_error_state.lock().get(&endpoint.string()).cloned().unwrap_or_default()
}

fn in_memory_endpoints(count: usize) -> Endpoints {
    Endpoints(
        (0..count)
            .map(|index| s3lite_types::cmd::new_endpoint(&format!("http://node-{index}.invalid:9000/archive")).unwrap())
            .collect(),
    )
}

#[derive(Debug, PartialEq, Eq)]
enum BucketCall {
    Inspect(String),
    Heal {
        bucket: String,
        recreate: bool,
        remove: bool,
    },
    Create(String),
    Delete(String),
}

struct MemoryBucketPeer {
    id: &'static str,
    pools: parking_lot::Mutex<Vec<i64>>,
    buckets: Vec<crate::BucketInfo>,
    list_error: Option<StorageError>,
    delete_error: Option<StorageError>,
    heal_error: Option<StorageError>,
    make_error: Option<StorageError>,
    calls: parking_lot::Mutex<Vec<BucketCall>>,
}

impl MemoryBucketPeer {
    fn new(id: &'static str, pool: i64, buckets: &[&str]) -> Self {
        Self {
            id,
            pools: parking_lot::Mutex::new(vec![pool]),
            buckets: buckets
                .iter()
                .map(|name| crate::BucketInfo {
                    name: (*name).to_string(),
                    ..Default::default()
                })
                .collect(),
            list_error: None,
            delete_error: None,
            heal_error: None,
            make_error: None,
            calls: parking_lot::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl crate::PeerS3Client for MemoryBucketPeer {
    async fn list_buckets(
        &self,
        _: &s3lite_ctx::Ctx,
        _: crate::BucketOptions,
    ) -> anyhow::Result<Vec<crate::BucketInfo>> {
        match self.list_error {
            Some(error) => Err(error.into()),
            None => Ok(self.buckets.clone()),
        }
    }

    async fn get_bucket_info(
        &self,
        _: &s3lite_ctx::Ctx,
        bucket: &str,
        _: crate::BucketOptions,
    ) -> anyhow::Result<crate::BucketInfo> {
        self.calls.lock().push(BucketCall::Inspect(bucket.to_string()));
        self.buckets
            .iter()
            .find(|info| info.name == bucket)
            .cloned()
            .ok_or_else(|| StorageError::VolumeNotFound.into())
    }

    async fn heal_bucket(
        &self,
        _: &s3lite_ctx::Ctx,
        bucket: &str,
        options: crate::admin_types::HealOpts,
    ) -> anyhow::Result<crate::admin_types::HealResultItem> {
        self.calls.lock().push(BucketCall::Heal {
            bucket: bucket.to_string(),
            recreate: options.recreate,
            remove: options.remove,
        });
        if let Some(error) = self.heal_error {
            return Err(error.into());
        }
        let mut result = crate::admin_types::HealResultItem::default();
        result.before.drives.push(crate::admin_types::HealDriveInfo {
            endpoint: self.id.to_string(),
            state: "before".to_string(),
            ..Default::default()
        });
        result.after.drives.push(crate::admin_types::HealDriveInfo {
            endpoint: self.id.to_string(),
            state: "after".to_string(),
            ..Default::default()
        });
        Ok(result)
    }

    async fn make_bucket(&self, _: &s3lite_ctx::Ctx, bucket: &str, _: crate::MakeBucketOptions) -> anyhow::Result<()> {
        self.calls.lock().push(BucketCall::Create(bucket.to_string()));
        self.make_error.map_or(Ok(()), |error| Err(error.into()))
    }

    async fn delete_bucket(
        &self,
        _: &s3lite_ctx::Ctx,
        bucket: &str,
        _: crate::DeleteBucketOptions,
    ) -> anyhow::Result<()> {
        self.calls.lock().push(BucketCall::Delete(bucket.to_string()));
        self.delete_error.map_or(Ok(()), |error| Err(error.into()))
    }

    fn set_pools(&self, pools: Vec<i64>) {
        *self.pools.lock() = pools;
    }

    fn get_pools(&self) -> Vec<i64> {
        self.pools.lock().clone()
    }
}

fn cluster_with(peers: &[Arc<MemoryBucketPeer>], pools_count: usize) -> crate::S3PeerSys {
    let app = Box::leak(Box::new(AppState::new()));
    crate::S3PeerSys {
        peer_clients: peers
            .iter()
            .map(|peer| peer.clone() as Arc<dyn crate::PeerS3Client>)
            .collect(),
        pools_count,
        heal: &app.heal,
    }
}

mod drives_error_tests;
mod cluster_quorum_tests;
