use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BucketMetadata, ConfigError, GLOBAL_CONTEXT, ObjectLayer, RemoteTargetConnectionErr,
    ReplState, SITE_HEAL_TIME_INTERVAL, SrState, admin_types, get_site_client,
    new_bucket_metadata, time_is_zero,
};
use std::collections::HashMap;
use std::sync::Arc;
use futures::FutureExt;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::err_sr_backend_issue;
use crate::site_replication::constants::REPLICATION_STATUS_FIELD;
use crate::site_replication::site_cell_tables::SiteCellTables;
use crate::site_replication::site_status_assembler::SiteStatusAssembler;
use crate::site_replication::site_meta_info_collector::SiteMetaInfoCollector;
use crate::site_replication::bucket_lookup::BucketLookup;
use crate::site_replication::sr_status_info::SrStatusInfo;

impl SiteReplicationSys {
/// Asks this site and every peer for its meta info; the reports come back in the order of the returned deployment index.
    pub(super) async fn fetch_site_reports(
        &self,
        replication: &ReplState,
        obj_api: &Arc<dyn ObjectLayer>,
        options: &admin_types::SRStatusOptions,
        state: &SrState,
    ) -> Result<(Vec<admin_types::SRInfo>, HashMap<String, usize>)> {
        let deps = self.deps();
        let reports = parking_lot::Mutex::new(vec![admin_types::SRInfo::default(); state.peers.len()]);
        let deployment_index: HashMap<String, usize> = state.peers.keys().enumerate().map(|(position, deployment_id)| (deployment_id.clone(), position)).collect();

        let conc_result = state
            .conc_do(
                deps.repl,
                Some(Box::new(|| {
                    async {
                        let report = self.site_replication_meta_info(replication, obj_api, options.clone()).await?;
                        reports.lock()[deployment_index[&self.deployment_id()]] = report;
                        Ok::<(), anyhow::Error>(())
                    }
                    .boxed()
                })),
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    let (reports, deployment_index) = (&reports, &deployment_index);
                    async move {
                        let report = self.fetch_peer_report(state, &peer, options).await?;
                        reports.lock()[deployment_index[&deployment_id]] = report;
                        Ok::<(), anyhow::Error>(())
                    }
                    .boxed()
                }),
                REPLICATION_STATUS_FIELD,
            )
            .await;
        conc_result.map_err(err_sr_backend_issue)?;
        Ok((reports.into_inner(), deployment_index))
    }

/// The meta info of a peer; a peer that cannot be reached reports as an empty site.
    pub(super) async fn fetch_peer_report(&self, state: &SrState, peer: &admin_types::PeerInfo, options: &admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        let deps = self.deps();
        let creds = state.get_peer_creds(deps.iam)?;
        match get_site_client(deps, &peer.endpoint, &creds.access_key, &creds.secret_key) {
            Ok(site_client) => {
                // The report belongs to the site that was asked: a peer that does not know the setup answers with a report
                // that names no site, and the status is indexed by the deployment ids of the setup.
                let mut report = site_client.meta_info(options).await?;
                report.deployment_id = peer.deployment_id.clone();
                Ok(report)
            }
            Err(err) if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&err).is_some() => Ok(admin_types::SRInfo { deployment_id: peer.deployment_id.clone(), ..Default::default() }),
            Err(err) => Err(err),
        }
    }

/// siteReplicationStatus returns the site replication status across clusters participating in site replication.
    pub async fn compute_site_replication_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<SrStatusInfo> {
        let mut info = SrStatusInfo::default();
        let (state, enabled) = self.state_snapshot();
        if !enabled {
            return Ok(info);
        }
        // Local IAM reads can re-enter the replication lock. Remote work must
        // also leave topology changes free to proceed. Use one peer snapshot for
        // dispatch, result indexing and error reporting throughout this request.
        let (reports, deployment_index) = self.fetch_site_reports(replication, obj_api, &options, &state).await?;

        info.enabled = true;
        info.sites = state.peers.clone();
        info.updated_at = state.updated_at;
        let tables = SiteCellTables::collect(&reports);
        let mut assembler = SiteStatusAssembler { options: &options, reports, deployment_index, info };
        assembler.assemble(&tables);
        let mut info = assembler.info;
        if options.metrics {
            info.metrics = replication.site_replication_sys.get_site_metrics().await?;
        }

        // maximum buckets users etc seen across sites
        info.max_buckets = tables.buckets.len();
        info.max_users = tables.user_infos.len();
        info.max_groups = tables.group_descriptions.len();
        info.max_policies = tables.policies.len();
        info.max_ilm_expiry_rules = tables.ilm_expiry_rules.len();
        Ok(info)
    }
}

impl SiteReplicationSys {
pub fn get_sr_cached_iam_info(&self) -> (admin_types::SRInfo, bool) {
        let cache = self.iam_meta_cache.read();
        if time_is_zero(&cache.last_update) {
            return (admin_types::SRInfo::default(), false);
        }
        if (Timestamp::now() - cache.last_update).to_std().unwrap_or_default() < SITE_HEAL_TIME_INTERVAL {
            return (cache.sr_iam_info.clone(), true);
        }
        (admin_types::SRInfo::default(), false)
    }

pub fn sr_cache_iam_info(&self, info: admin_types::SRInfo) {
        let mut cache = self.iam_meta_cache.write();
        cache.sr_iam_info = info;
        cache.last_update = Timestamp::now();
    }
}

impl SiteReplicationSys {
/// The stored metadata of a bucket, the metadata of a new bucket when there is none.
    pub async fn bucket_metadata_or_default(&self, bucket: &str) -> Result<BucketMetadata> {
        match self.deps().bucket_metadata_sys().get_config_from_disk(&GLOBAL_CONTEXT, bucket).await {
            Ok(metadata) => Ok(metadata),
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Ok(new_bucket_metadata(bucket)),
            Err(error) => Err(err_sr_backend_issue(error)),
        }
    }

/// Records the peer state in `info` when asked for; `false` when site replication is not enabled.
    pub(super) fn fill_peer_state(&self, info: &mut admin_types::SRInfo, options: &admin_types::SRStatusOptions) -> bool {
        let _read_guard = self.r_lock();
        if !*self.enabled.read() {
            return false;
        }
        if options.peer_state {
            let state = self.state.read();
            info.state = admin_types::SRStateInfo { name: state.name.clone(), peers: state.peers.clone().into(), updated_at: state.updated_at, ..Default::default() };
        }
        true
    }

/// SiteReplicationMetaInfo returns the metadata info on buckets, policies etc for the replicated site
    pub async fn site_replication_meta_info(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        let mut info = admin_types::SRInfo::default();
        if !self.fill_peer_state(&mut info, &options) {
            return Ok(info);
        }
        info.deployment_id = self.deployment_id();
        let collector = SiteMetaInfoCollector { site: self, replication, object_layer: obj_api, options: &options };
        if (options.buckets || options.entity == admin_types::SR_BUCKET_ENTITY) && matches!(collector.collect_buckets(&mut info).await?, BucketLookup::Missing) {
            return Ok(info);
        }
        if collector.wants_iam_cache() {
            // serialize SiteReplicationMetaInfo calls - if data in cache is within
            // healing interval, avoid fetching IAM data again from disk.
            let (mut meta_info, found) = self.get_sr_cached_iam_info();
            if found {
                // PeerState belongs to this request, not to the cached IAM data.
                meta_info.state = info.state.clone();
                return Ok(meta_info);
            }
        }
        collector.collect_iam_entities(&mut info).await?;
        // cache SR metadata info for IAM
        if collector.wants_iam_cache() {
            self.sr_cache_iam_info(info.clone());
        }
        Ok(info)
    }
}
