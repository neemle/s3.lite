use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    GLOBAL_CONTEXT, IamError, MakeBucketOptions, NewServiceAccountOpts,
    SITE_REPLICATOR_SVC_ACC, SrState, admin_types, get_site_client, site_netperf, time_is_zero,
    utc_now, wrap_sr_err,
};
use anyhow::anyhow;
use std::collections::HashMap;
use std::time::Duration;
use crate::internal::auth;
use futures::FutureExt;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{err_eq, err_sr_peer_resp, err_sriam_config_mismatch, make_bucket_options_map};
use crate::site_replication::constants::{CONFIGURE_REPLICATION, DELETE_BUCKET, MAKE_BUCKET_WITH_VERSION};
use crate::site_replication::peer_site_info::PeerSiteInfo;

impl SiteReplicationSys {
/// The service account a joining request names, created on this site when it does not exist yet.
    pub(super) async fn ensure_joining_service_account(&self, arg: &admin_types::SRPeerJoinReq) -> Result<auth::Credentials> {
        let iam_sys = &self.deps().iam_sys();
        match iam_sys.get_service_account(&GLOBAL_CONTEXT, &arg.svc_acct_access_key).await {
            Ok((credentials, _)) => Ok(credentials),
            Err(err) if err_eq(&err, &IamError::NoSuchServiceAccount) => {
                let options = NewServiceAccountOpts {
                    access_key: arg.svc_acct_access_key.clone(),
                    secret_key: arg.svc_acct_secret_key.clone(),
                    allow_site_replicator_account: arg.svc_acct_access_key == SITE_REPLICATOR_SVC_ACC,
                    ..Default::default()
                };
                iam_sys.new_service_account(&GLOBAL_CONTEXT, &arg.svc_acct_parent, Vec::new(), options).await.map(|(credentials, _)| credentials)
            }
            Err(err) => Err(err),
        }
    }

/// GetIDPSettings returns info about the configured identity provider. It is
    /// used to validate that all peers have the same IDP.
    pub async fn get_idp_settings(&self) -> admin_types::IDPSettings {
        let mut settings = admin_types::IDPSettings::default();
        settings.ldap = admin_types::LDAPSettings {
            is_ldap_enabled: self.deps().iam_sys().ldap_config().read().enabled(),
            ldap_user_dn_search_base: self.deps().iam_sys().ldap_config().read().ldap.user_dn_search_base_dist_name.clone(),
            ldap_user_dn_search_filter: self.deps().iam_sys().ldap_config().read().ldap.user_dn_search_filter.clone(),
            ldap_group_search_base: self.deps().iam_sys().ldap_config().read().ldap.group_search_base_dist_name.clone(),
            ldap_group_search_filter: self.deps().iam_sys().ldap_config().read().ldap.group_search_filter.clone(),
            ..Default::default()
        };
        settings.open_id = self.deps().iam_sys().open_id_config().read().get_settings();
        if settings.open_id.enabled {
            settings.open_id.region = self.deps().cfg.site.snapshot().region();
        }
        settings
    }
}

impl SiteReplicationSys {
pub async fn validate_idp_settings(&self, peers: &[PeerSiteInfo]) -> Result<()> {
        let deps = self.deps();
        let mut all_settings: Vec<admin_types::IDPSettings> = Vec::with_capacity(peers.len());
        for peer in peers {
            if peer.self_site {
                all_settings.push(self.get_idp_settings().await);
                continue;
            }

            let site_client = match get_site_client(deps, &peer.endpoint, &peer.access_key, &peer.secret_key) {
                Ok(client) => client,
                Err(error) => return Err(err_sr_peer_resp(anyhow!("unable to create site client for {}: {}", peer.name, error))),
            };

            let is = match site_client.idp_settings().await {
                Ok(i) => i,
                Err(error) => return Err(err_sr_peer_resp(anyhow!("unable to fetch IDP settings from {}: {}", peer.name, error))),
            };
            all_settings.push(is);
        }

        for i in 1..all_settings.len() {
            // reflect.DeepEqual
            if all_settings[i] != all_settings[0] {
                return Err(err_sriam_config_mismatch(&peers[0].name, &peers[i].name, all_settings[0].clone(), all_settings[i].clone()));
            }
        }

        Ok(())
    }

/// Netperf for site-replication net perf
    pub async fn netperf(&self, duration: Duration) -> Result<admin_types::SiteNetPerfResult> {
        let infos = self.cluster_info();
        let node_results = futures::future::join_all(infos.sites.iter().map(|site| self.site_netperf_result(&site.deployment_id, duration))).await;
        Ok(admin_types::SiteNetPerfResult { node_results, ..Default::default() })
    }

/// The network performance of one site. The local site runs the test itself (siteNetperf: DevNull streams to the
    /// others); the others run theirs when asked (NetPerf).
    pub(super) async fn site_netperf_result(&self, deployment_id: &str, duration: Duration) -> admin_types::SiteNetPerfNodeResult {
        let client = match self.get_site_client(deployment_id).await {
            Ok(client) => client,
            Err(err) => return admin_types::SiteNetPerfNodeResult { error: err.to_string(), ..Default::default() },
        };
        if self.deployment_id() == deployment_id {
            let mut result = site_netperf(self.deps().app, &GLOBAL_CONTEXT, duration).await;
            result.endpoint = client.endpoint().to_string();
            return result;
        }
        client
            .net_perf(duration)
            .await
            .unwrap_or_else(|err| admin_types::SiteNetPerfNodeResult { endpoint: client.endpoint().to_string(), error: err.to_string(), ..Default::default() })
    }

/// GetClusterInfo - returns site replication information.
    pub async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        Ok(self.cluster_info())
    }

/// The site replication information of this site: empty while site replication is off.
    pub fn cluster_info(&self) -> admin_types::SiteReplicationInfo {
        let mut info = admin_types::SiteReplicationInfo::default();
        let _g = self.r_lock();
        if !*self.enabled.read() {
            return info;
        }

        let state = self.state.read();
        info.enabled = true;
        info.name = state.name.clone();
        info.sites = state.peers.values().cloned().collect();
        info.sites.sort_by(|left, right| left.name.cmp(&right.name));

        info.service_account_access_key = state.service_account_access_key.clone();
        info
    }
}

impl SiteReplicationSys {
/// MakeBucketHook - called during a regular make bucket call when cluster
    /// replication is enabled. It is responsible for the creation of the same bucket
    /// on remote clusters, and creating replication rules on local and peer
    /// clusters.
    pub async fn make_bucket_hook(&self, bucket: &str, mut options: MakeBucketOptions) -> Result<()> {
        // At this point, the local bucket is created.
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        options.created_at = self.bucket_creation_time(bucket, &options).await;
        let options_map = make_bucket_options_map(&options);

        // Create bucket and enable versioning on all peers.
        let make_bucket_conc_err = self.make_bucket_on_peers(&state, bucket, &options, &options_map).await;
        // Create bucket remotes and add replication rules for the bucket on self and peers.
        let make_remotes_conc_err = self.configure_bucket_replication_on_peers(&state, bucket).await;

        make_bucket_conc_err?;
        make_remotes_conc_err
    }

pub(super) async fn bucket_creation_time(&self, bucket: &str, options: &MakeBucketOptions) -> Timestamp {
        let created_at = self.deps().bucket_metadata_sys().created_at(bucket).await.unwrap_or_default();
        if !time_is_zero(&created_at) {
            return created_at;
        }
        if !time_is_zero(&options.created_at) {
            return options.created_at;
        }
        // Never send a create without a time: peers holding a deletion tombstone could not order it (upstream #241).
        utc_now()
    }

pub(super) async fn make_bucket_on_peers(&self, state: &SrState, bucket: &str, options: &MakeBucketOptions, options_map: &HashMap<String, String>) -> Result<()> {
        let deps = self.deps();
        state
            .conc_do(
                deps.repl,
                Some(Box::new(|| {
                    async { state.annotate_err(MAKE_BUCKET_WITH_VERSION, self.peer_bucket_make_with_versioning_handler(bucket, options.clone()).await) }.boxed()
                })),
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    async move {
                        let site_client = state.get_site_client(deps, &deployment_id)?;
                        state.annotate_peer_err(&peer.name, MAKE_BUCKET_WITH_VERSION, site_client.bucket_ops(bucket, admin_types::MAKE_WITH_VERSIONING_BKT_OP, Some(options_map)).await)
                    }
                    .boxed()
                }),
                MAKE_BUCKET_WITH_VERSION,
            )
            .await
    }

pub(super) async fn configure_bucket_replication_on_peers(&self, state: &SrState, bucket: &str) -> Result<()> {
        let deps = self.deps();
        state
            .conc_do(
                deps.repl,
                Some(Box::new(|| {
                    async { state.annotate_err(CONFIGURE_REPLICATION, self.peer_bucket_configure_repl_handler(deps.repl, bucket).await) }.boxed()
                })),
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    async move {
                        let site_client = state.get_site_client(deps, &deployment_id)?;
                        state.annotate_peer_err(&peer.name, CONFIGURE_REPLICATION, site_client.bucket_ops(bucket, admin_types::CONFIGURE_REPL_BKT_OP, None).await)
                    }
                    .boxed()
                }),
                CONFIGURE_REPLICATION,
            )
            .await
    }

/// DeleteBucketHook - called during a regular delete bucket call when cluster
    /// replication is enabled. It is responsible for the deletion of the same bucket
    /// on remote clusters.
    pub async fn delete_bucket_hook(&self, bucket: &str, force_delete: bool) -> Result<()> {
        let deps = self.deps();
        // At this point, the local bucket is deleted.

        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }

        let op = if force_delete { admin_types::FORCE_DELETE_BUCKET_BKT_OP } else { admin_types::DELETE_BUCKET_BKT_OP };

        let state_ref = &state;
        let op_ref = &op;

        // Send bucket delete to other clusters.
        let cerr = state
            .conc_do(
                deps.repl,
                None,
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    async move {
                        let state = state_ref;
                        let site_client = match state.get_site_client(deps, &deployment_id) {
                            Ok(client) => client,
                            Err(error) => return Err(wrap_sr_err(error).into()),
                        };

                        state.annotate_peer_err(&peer.name, DELETE_BUCKET, site_client.bucket_ops(bucket, op_ref.clone(), None).await)
                    }
                    .boxed()
                }),
                DELETE_BUCKET,
            )
            .await;
        cerr
    }
}
