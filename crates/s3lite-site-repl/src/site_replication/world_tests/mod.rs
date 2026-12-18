//! The process a site replication system runs in, built from doubles: the object layer of the drives in memory, the real IAM
//! system over it, the bucket metadata system that records its writes, and no peers of the process itself.
use super::state_workflow_tests::ConfigObjects;
use super::*;
use crate::internal::config::identity::{ldap, openid, plugin as identity_plugin};
use crate::internal::config::policy::plugin as policy_plugin;
use crate::{AppState, AuthCtx, AuthPorts, IAMSys, NoPeers, ObjectLayer, SrState, admin_types, new_iam_sys_with};
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::SrDeps;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub(crate) mod bucket_meta;
pub(crate) mod dns;
pub(crate) mod notification;
pub(crate) mod peer;
pub(crate) mod pools;
pub(crate) mod replication_pool;
pub(crate) mod targets;

pub(crate) use bucket_meta::{FakeBucketMeta, ReplicationAnswer, Write};
pub(crate) use targets::FakeTargets;

pub(crate) const LOCAL_ID: &str = "local";
pub(crate) const ROOT_KEY: &str = "unit-root";

fn register_identity_defaults() {
    static DEFAULTS: std::sync::Once = std::sync::Once::new();
    DEFAULTS.call_once(|| {
        crate::internal::config::register_default_kvs(HashMap::from([
            (crate::internal::config::IDENTITY_OPEN_ID_SUB_SYS.to_owned(), openid::DEFAULT_KVS.clone()),
            (crate::internal::config::IDENTITY_LDAP_SUB_SYS.to_owned(), ldap::DEFAULT_KVS.clone()),
            (crate::internal::config::IDENTITY_PLUGIN_SUB_SYS.to_owned(), identity_plugin::DEFAULT_KVS.clone()),
            (crate::internal::config::POLICY_PLUGIN_SUB_SYS.to_owned(), policy_plugin::DEFAULT_KVS.clone()),
        ]));
    });
}

pub(crate) struct World {
    pub(crate) app: &'static AppState,
    pub(crate) site: Arc<SiteReplicationSys>,
    pub(crate) objects: Arc<ConfigObjects>,
    pub(crate) layer: Arc<dyn ObjectLayer>,
    pub(crate) meta: Arc<FakeBucketMeta>,
    pub(crate) targets: Arc<FakeTargets>,
    pub(crate) iam: Arc<IAMSys>,
}

impl World {
    /// A site whose IAM system is loaded from its (empty) drives, and which is not part of any setup yet.
    pub(crate) async fn new() -> World {
        register_identity_defaults();
        let app = Box::leak(Box::new(AppState::new()));
        let objects = Arc::new(ConfigObjects::new());
        let layer: Arc<dyn ObjectLayer> = objects.clone();
        app.infra.objects.svc_set(Some(objects.clone()));
        app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
        app.cells.rt.deployment_id_ptr.store(Some(Arc::new(LOCAL_ID.into())));
        *app.cells.cfg.server_config.write() = Some(crate::internal::config::new());
        let meta = Arc::new(FakeBucketMeta::default());
        app.buckets.bucket_metadata_sys.svc_set(Some(meta.clone()));
        let targets = Arc::new(FakeTargets::default());
        app.repl.bucket_target_sys.svc_set(Some(targets.clone()));
        *AuthCtx::of(app).active_cred().write() = crate::internal::auth::create_credentials(ROOT_KEY, "unit-root-secret-key").unwrap();
        let iam = Arc::new(new_iam_sys_with(AuthCtx::of(app)));
        *app.iam.iam_sys.write() = Some(iam.clone());
        IAMSys::initialize(&iam, &Ctx::background(), layer.clone(), None, Duration::from_secs(90)).await;
        let site = Arc::new(SiteReplicationSys::default());
        site.set_deps(SrDeps::of(app));
        app.repl.site_replication_sys.svc_set(Some(site.clone()));
        World { app, site, objects, layer, meta, targets, iam }
    }

    /// The same site, grouped with the sites of `peers` (name, deployment id, endpoint); this site is "London".
    pub(crate) async fn join(&self, peers: &[(&str, &str, &str)]) -> SrState {
        let peer = |name: &str, id: &str, endpoint: &str| admin_types::PeerInfo { deployment_id: id.into(), name: name.into(), endpoint: endpoint.into(), ..Default::default() };
        let mut state = SrState {
            name: "London".into(),
            peers: HashMap::from([(LOCAL_ID.to_string(), peer("London", LOCAL_ID, "https://london.example"))]),
            service_account_access_key: crate::SITE_REPLICATOR_SVC_ACC.into(),
            updated_at: s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0),
        };
        for (name, id, endpoint) in peers {
            state.peers.insert((*id).into(), peer(name, id, endpoint));
        }
        let options = crate::NewServiceAccountOpts { access_key: crate::SITE_REPLICATOR_SVC_ACC.into(), secret_key: peer::PEER_SECRET.into(), allow_site_replicator_account: true, ..Default::default() };
        self.iam.new_service_account(&Ctx::background(), ROOT_KEY, Vec::new(), options).await.unwrap();
        self.site.save_to_disk(state.clone()).await.unwrap();
        state
    }
}

/// A policy that lets its holder read objects.
pub(crate) fn reader_policy() -> crate::pkg::policy::Policy {
    crate::pkg::policy::parse_config(&br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#[..]).unwrap()
}

impl World {
    /// The IAM data a group has: the policy `readers`, the user `alice` with her service account `alice-svc`, and the group
    /// `devs` with her in it; `devs` and `alice` hold `readers`.
    pub(crate) async fn seed_iam(&self) {
        use crate::{IAMUserType, MappedPolicyKey, NewServiceAccountOpts, REG_USER, UNKNOWN_IAM_USER_TYPE};
        let ctx = Ctx::background();
        let alice = admin_types::AddOrUpdateUserReq { secret_key: "alice-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
        self.iam.create_user(&ctx, "alice", alice).await.unwrap();
        self.iam.set_policy(&ctx, "readers", reader_policy()).await.unwrap();
        self.iam.add_users_to_group(&ctx, "devs", vec!["alice".into()]).await.unwrap();
        self.iam.policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: UNKNOWN_IAM_USER_TYPE, is_group: true }, "readers").await.unwrap();
        let options = NewServiceAccountOpts { access_key: "alice-svc".into(), secret_key: "alice-svc-secret-key".into(), ..Default::default() };
        self.iam.new_service_account(&ctx, "alice", Vec::new(), options).await.unwrap();
        self.iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice", user_type: REG_USER as IAMUserType, is_group: false }, "readers").await.unwrap();
    }
}

/// A site grouped with one peer, "Dublin" (deployment id `west`), that is a loopback listener: the world and the peer it calls.
pub(crate) async fn world_with_peer() -> (World, Arc<peer::PeerState>) {
    let world = World::new().await;
    let (peer, address) = peer::start("west").await;
    world.join(&[("Dublin", "west", &format!("http://{address}"))]).await;
    (world, peer)
}

/// A site grouped with two peers, "Dublin" (`west`) and "Paris" (`east`), both loopback listeners.
pub(crate) async fn world_with_two_peers() -> (World, Arc<peer::PeerState>, Arc<peer::PeerState>) {
    let world = World::new().await;
    let (west, west_address) = peer::start("west").await;
    let (east, east_address) = peer::start("east").await;
    world.join(&[("Dublin", "west", &format!("http://{west_address}")), ("Paris", "east", &format!("http://{east_address}"))]).await;
    (world, west, east)
}

impl World {
    /// A bucket this site deleted and has not yet told its peers of: deleted in the layer, its record kept.
    pub(crate) async fn owe_bucket_delete(&self, bucket: &str) {
        let created = s3lite_time::Timestamp::from_secs_nanos(1_700_000_100, 0);
        let deleted = s3lite_time::Timestamp::from_secs_nanos(1_700_000_200, 0);
        self.objects.add_deleted_bucket(bucket, created, deleted);
        let scope = self.site.bucket_delete_scope().await.unwrap();
        let record = crate::SrBucketDelete { scope, target_created_at: created, deleted_at: deleted, retry: true };
        crate::save_config(&crate::GLOBAL_CONTEXT, &self.layer, &crate::SrBucketDelete::path(bucket), &serde_json::to_vec(&record).unwrap()).await.unwrap();
    }
}

impl World {
    /// The metadata file of a bucket on the drives, as the bucket metadata system keeps it.
    pub(crate) fn store_bucket_file(&self, metadata: &crate::BucketMetadata) {
        self.objects.put_bucket_file(metadata);
    }
}

impl World {
    /// The DNS record store of this process (recording the names put and deleted).
    pub(crate) fn install_dns(&self) -> Arc<dns::RecordingDns> {
        let store = Arc::new(dns::RecordingDns::default());
        self.site.deps().cfg.dns.svc_set(Some(store.clone()));
        store
    }
}

impl World {
    /// The pool layer of this process, the one that records the deletions of bucket paths on the peers of the cluster.
    pub(crate) fn install_pools(&self) -> Arc<pools::RecordingPools> {
        let pools = Arc::new(pools::RecordingPools::default());
        self.app.infra.pools.svc_set(Some(pools.clone()));
        pools
    }
}

impl World {
    /// The replication pool of this process (recording the resyncs it is asked for) and the metrics of the site resync.
    pub(crate) fn install_resync(&self) -> Arc<replication_pool::RecordingReplicationPool> {
        let pool = Arc::new(replication_pool::RecordingReplicationPool::default());
        self.app.repl.replication_pool.set(Some(pool.clone()));
        let app: &'static AppState = self.app;
        let metrics = s3lite_service_core::cmd::new_site_resync_metrics(&app.repl, &app.infra, &Ctx::background());
        self.app.repl.site_resync_metrics.svc_set(Some(metrics));
        pool
    }
}

impl World {
    /// Peers that answer what the test scripted instead of a cluster without peers.
    pub(crate) fn install_notifications(&self) -> Arc<notification::ScriptedPeers> {
        let peers = Arc::new(notification::ScriptedPeers::default());
        self.app.notify.notification_sys.svc_set(Some(peers.clone()));
        peers
    }
}
