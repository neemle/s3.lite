use crate::prelude::Result;
use base64::Engine;
use crate::{
    DeleteBucketOptions, ENABLED_BUCKET_OBJECT_LOCK_CONFIG, MakeBucketOptions, ObjectLayer,
    SiteClient, SrState, admin_types,
};
use anyhow::anyhow;
use std::collections::HashMap;
use std::sync::Arc;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::constants::{CONFIGURE_REPLICATION, DELETE_BUCKET, MAKE_BUCKET_WITH_VERSION};
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::sr_status_info::SrStatusInfo;
use crate::site_replication::bucket_presence::BucketPresence;

/// One healing of a bucket across the sites (healBucket).
pub(super) struct BucketHeal<'heal> {
    pub(super) site: &'heal SiteReplicationSys,
    pub(super) state: SrState,
    pub(super) info: &'heal SrStatusInfo,
    pub(super) bucket: &'heal str,
    pub(super) presence: BucketPresence,
    pub(super) latest_meta: SrBucketMetaInfo,
    pub(super) latest_peer_name: String,
}

impl BucketHeal<'_> {
pub(super) fn peer_name(&self, deployment_id: &str) -> String {
        self.info.sites.get(deployment_id).map_or_default(|peer| peer.name.clone())
    }

pub(super) fn site_client(&self, deployment_id: &str) -> Result<SiteClient> {
        self.state
            .get_site_client(self.site.deps(), deployment_id)
            .map_err(|error| self.state.annotate_err(CONFIGURE_REPLICATION, Err(anyhow!("unable to use site client for {deployment_id}: {error}"))).unwrap_err())
    }

pub fn failure_of_local_heal(&self, annotation: &str, error: anyhow::Error) -> anyhow::Error {
        let failure = anyhow!("error healing bucket for site replication {error} from {} -> {}", self.latest_peer_name, self.peer_name(&self.site.deployment_id()));
        self.state.annotate_err(annotation, Err(failure)).unwrap_err()
    }

/// The options to create the bucket with, and the same as the peers get them.
    pub fn make_bucket_options(&self) -> Result<(MakeBucketOptions, HashMap<String, String>)> {
        let created_at = self.latest_meta.created_at;
        let mut options = MakeBucketOptions { versioning_enabled: true, created_at, ..Default::default() };
        let mut options_map: HashMap<String, String> = HashMap::new();
        options_map.insert("versioningEnabled".to_string(), "true".to_string());
        options_map.insert("createdAt".to_string(), created_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true));

        if let Some(encoded) = &self.latest_meta.object_lock_config {
            let config = base64::engine::general_purpose::STANDARD.decode(encoded)?;
            if config[..] == ENABLED_BUCKET_OBJECT_LOCK_CONFIG[..] {
                options_map.insert("lockEnabled".to_string(), "true".to_string());
                options.lock_enabled = true;
            }
        }
        Ok((options, options_map))
    }

/// Creates the bucket where it is missing and configures the replication from this site to the others.
    pub(super) async fn create_missing(&self) -> Result<()> {
        let (options, options_map) = self.make_bucket_options()?;
        for deployment_id in self.presence.missing_bucket.iter() {
            let peer_name = self.peer_name(deployment_id);
            if *deployment_id == self.site.deployment_id() {
                self.create_locally(&options).await?;
                continue;
            }
            let site_client = self.site_client(deployment_id)?;
            site_client.bucket_ops(self.bucket, admin_types::MAKE_WITH_VERSIONING_BKT_OP, Some(&options_map)).await.map_err(|error| self.annotated_peer_failure(&peer_name, MAKE_BUCKET_WITH_VERSION, error))?;
            site_client.bucket_ops(self.bucket, admin_types::CONFIGURE_REPL_BKT_OP, None).await.map_err(|error| self.annotated_peer_failure(&peer_name, CONFIGURE_REPLICATION, error))?;
        }
        // configure replication from current cluster to other clusters
        self.site
            .peer_bucket_configure_repl_handler(self.site.deps().repl, self.bucket)
            .await
            .map_err(|error| self.state.annotate_err(CONFIGURE_REPLICATION, Err(error)).unwrap_err())
    }

async fn create_locally(&self, options: &MakeBucketOptions) -> Result<()> {
        let created = self.site.peer_bucket_make_with_versioning_handler(self.bucket, options.clone()).await;
        created.map_err(|error| self.failure_of_local_heal(MAKE_BUCKET_WITH_VERSION, error))
    }

pub async fn delete_locally(&self) -> Result<()> {
        let deleted = self.site.peer_bucket_delete_handler(self.bucket, DeleteBucketOptions { force: true, ..Default::default() }).await;
        deleted.map_err(|error| self.failure_of_local_heal(DELETE_BUCKET, error))
    }

fn annotated_peer_failure(&self, peer_name: &str, annotation: &str, error: anyhow::Error) -> anyhow::Error {
        self.state.annotate_peer_err(peer_name, annotation, Err(error)).unwrap_err()
    }

/// All buckets are marked deleted across sites at this point. It should be safe to purge the deleted bucket entry
    /// from disk.
    pub(super) async fn purge_deleted(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        for deployment_id in self.presence.missing_bucket.iter() {
            if *deployment_id == self.site.deployment_id() {
                self.site.purge_deleted_bucket(obj_api, self.bucket).await;
                continue;
            }
            let site_client = self.site_client(deployment_id)?;
            site_client
                .bucket_ops(self.bucket, admin_types::PURGE_DELETED_BUCKET_OP, None)
                .await
                .map_err(|error| self.annotated_peer_failure(&self.peer_name(deployment_id), DELETE_BUCKET, error))?;
        }
        Ok(())
    }

/// Marks buckets deleted on remaining peers.
    pub(super) async fn mark_deleted(&self) -> Result<()> {
        for deployment_id in self.presence.with_bucket.iter() {
            if *deployment_id == self.site.deployment_id() {
                self.delete_locally().await?;
                continue;
            }
            let site_client = self.site_client(deployment_id)?;
            site_client
                .bucket_ops(self.bucket, admin_types::FORCE_DELETE_BUCKET_BKT_OP, None)
                .await
                .map_err(|error| self.annotated_peer_failure(&self.peer_name(deployment_id), DELETE_BUCKET, error))?;
        }
        Ok(())
    }
}
