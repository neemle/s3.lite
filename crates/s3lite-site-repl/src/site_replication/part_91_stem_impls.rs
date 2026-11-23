//! `impl SiteReplicationSys` blocks that sat inside the IAM revision and site-peer stems of the Go port; the type and its impl blocks live in one crate now.
#![warn(unused_must_use)]
use crate::site_replication::part_01_macro_sentinel::SiteReplicationSys;
use s3lite_erasure::cmd::TIME_SENTINEL;
use s3lite_iam::{AuthPorts, IamStoreSlots, deletion_replication_items, iam_replication_marker};
use s3lite_iam::iam_replication_protocol::{
    IamRevisionBatchError, IamRevisionProgress, ReplicationItemBuilder,
    execute_iam_revision_request,
};
use s3lite_policy::domain::policy;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{
    AppState, BucketReplicationSources, SiteClient, batch, invalid_request,
    parse_bucket_policy_strict_bytes, parse_bucket_quota, parse_policy_snapshot_bytes, repl,
    time_from_pb,
};
use s3lite_service_core::cmd::hub_ports::{
    HubAny, SiteIamRevisionMetrics, SitePeerCredentialHandlers, SitePeerIamHandlers,
    SiteReplicationDiagnostics, SiteReplicationWiring,
};
use s3lite_service_core::cmd::iam_types::{
    IAM_REVISION_PROTOCOL, IamReplicationItem, IamRevisionBatch, MAX_IAM_REVISION_BATCH,
};
use s3lite_service_core::cmd::site_replication_types::{SrDeps, get_sr_bucket_delete_op};
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::iam::{IamRevision, snapshot};
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use crate::site_replication::ReaderPtr as _;
use crate::site_replication::ReqInfoPtr as _;
use crate::site_replication::Store as _;
use crate::site_replication::Type as _;
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_sitepb::pb;
use std::sync::atomic::Ordering;
use futures::FutureExt;

impl SiteReplicationSys {
    pub async fn replication_item(&self, ctx: &Ctx, item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        let store = self.deps().iam.store();
        ReplicationItemBuilder::new(ctx, store, &item).build().await
    }
}

impl SiteReplicationSys {
    pub async fn heal_iam_deletions(&self, ctx: &Ctx) -> Result<()> {
        let started = Timestamp::now();
        // TODO(port): Go uses a deferred closure to record metrics on every return; emulated by running body in an inner async block
        let outcome = self.heal_iam_deletions_inner(ctx).await;
        self.iam_revision_metrics.heal_duration_millis.store(started.elapsed().as_millis() as i64, Ordering::SeqCst);
        if outcome.is_err() {
            self.iam_revision_metrics.heal_failures.fetch_add(1, Ordering::SeqCst);
        } else {
            self.iam_revision_metrics.heal_last_success.store(Timestamp::now().unix(), Ordering::SeqCst);
        }
        outcome
    }

    pub async fn heal_iam_deletions_inner(&self, _ctx: &Ctx) -> Result<()> {
        let deps = self.deps();
        let _heal_guard = self.iam_heal_mu.lock().await;
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let snapshot = deps.iam.store().revision_index().snapshot();
        let items = deletion_replication_items(deps.iam, &snapshot);
        if items.is_empty() {
            return Ok(());
        }
        self.iam_revision_progress.lock().retain(|peer_id, _| state.peers.contains_key(peer_id));
        let site = self;
        let state_ref = &state;
        let items_ref = &items;
        let snapshot_ref = &snapshot;
        let converged = state.conc_do(deps.repl, None, Box::new(move |peer_id: String, _peer: admin_types::PeerInfo| async move {
            let client = state_ref.get_site_client(deps, &peer_id)?;
            PeerReplay { site, peer_id: &peer_id, client, items: items_ref, known_revisions: snapshot_ref }.run().await
        }.boxed()), "IAM revision convergence").await;
        converged
    }
}

impl SiteReplicationSys {
    /// Applies an IAM item replicated by a peer.
    pub async fn peer_replicate_iam_item(&self, item: admin_types::SRIAMItem) -> Result<()> {
        let at = item.updated_at;
        match item.type_.as_str() {
            admin_types::SRIAM_ITEM_POLICY => self.peer_policy_item(&item).await,
            admin_types::SRIAM_ITEM_SVC_ACC => self.peer_svc_acc_change_handler(item.svc_acc_change, at).await,
            admin_types::SRIAM_ITEM_POLICY_MAPPING => self.peer_policy_mapping_handler(item.policy_mapping, at).await,
            admin_types::SRIAM_ITEM_STS_ACC => self.peer_sts_acc_handler(item.sts_credential, at).await,
            admin_types::SRIAM_ITEM_IAM_USER => self.peer_iam_user_change_handler(item.iam_user, at).await,
            admin_types::SRIAM_ITEM_GROUP_INFO => self.peer_group_info_change_handler(item.group_info, at).await,
            _ => Err(invalid_request()),
        }
    }

    async fn peer_policy_item(&self, item: &admin_types::SRIAMItem) -> Result<()> {
        let policy = match item.policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parse_policy_snapshot_bytes(raw)?).filter(|p| !p.is_blank()),
        };
        self.peer_add_policy_handler(&item.name, policy, item.updated_at).await
    }

    /// Applies a bucket metadata change replicated by a peer.
    pub async fn peer_replicate_bucket_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        if item.bucket.is_empty() {
            return Err(invalid_request());
        }
        match item.type_.as_str() {
            admin_types::SR_BUCKET_META_TYPE_POLICY => self.peer_bucket_policy_item(&item).await,
            admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG => self.peer_bucket_quota_item(&item).await,
            admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG => self.peer_bucket_object_lock_config_item(&item).await,
            _ => self.peer_bucket_config_item(item).await,
        }
    }

    /// The bucket configurations that are documents of their own (versioning, tags, SSE, CORS, expiry rules), and the other
    /// metadata changes.
    async fn peer_bucket_config_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        let (bucket, at) = (item.bucket.as_str(), item.updated_at);
        match item.type_.as_str() {
            admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG => self.peer_bucket_versioning_handler(bucket, item.versioning.clone(), at).await,
            admin_types::SR_BUCKET_META_TYPE_TAGS => self.peer_bucket_tagging_handler(bucket, item.tags.clone(), at).await,
            admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG => self.peer_bucket_sse_config_handler(bucket, item.sse_config.clone(), at).await,
            admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG => self.peer_bucket_cors_config_handler(bucket, item.cors.clone(), at).await,
            admin_types::SR_BUCKET_META_LC_CONFIG => self.peer_bucket_lc_config_handler(bucket, item.expiry_lc_config.clone(), at).await,
            _ => self.peer_bucket_metadata_update_handler(item.clone()).await,
        }
    }

    async fn peer_bucket_policy_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let policy = match item.policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parse_bucket_policy_strict_bytes(raw, &item.bucket)?).filter(|p| !p.is_blank()),
        };
        self.peer_bucket_policy_handler(&item.bucket, policy, item.updated_at).await
    }

    async fn peer_bucket_quota_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let quota = if item.quota.is_empty() { None } else { Some(parse_bucket_quota(&item.bucket, &item.quota)?) };
        self.peer_bucket_quota_config_handler(&item.bucket, quota, item.updated_at).await
    }

    /// A bucket operation a peer asks for: make with versioning, configure replication, delete, purge.
    pub async fn peer_bucket_op(&self, object_api: &Arc<dyn ObjectLayer>, request: &pb::BucketOpRequest) -> Result<()> {
        let bucket = request.bucket.as_str();
        let op = admin_types::BktOp::from(request.operation.clone());
        if op == admin_types::MAKE_WITH_VERSIONING_BKT_OP {
            let created = request.created_at.clone().map_or_else(|| TIME_SENTINEL.clone(), |t| time_from_pb(Some(t)));
            let options = MakeBucketOptions { lock_enabled: request.lock_enabled, versioning_enabled: request.versioning_enabled, force_create: request.force_create, created_at: created, ..Default::default() };
            self.peer_bucket_make_with_versioning_handler(bucket, options).await
        } else if op == admin_types::CONFIGURE_REPL_BKT_OP {
            self.peer_bucket_configure_repl_handler(self.deps().repl, bucket).await
        } else if op == admin_types::DELETE_BUCKET_BKT_OP || op == admin_types::FORCE_DELETE_BUCKET_BKT_OP {
            let options = DeleteBucketOptions { force: op == admin_types::FORCE_DELETE_BUCKET_BKT_OP, sr_delete_op: get_sr_bucket_delete_op(true), ..Default::default() };
            self.peer_bucket_delete_handler(bucket, options).await
        } else if op == admin_types::PURGE_DELETED_BUCKET_OP {
            self.purge_deleted_bucket(object_api, bucket).await;
            Ok(())
        } else {
            Err(invalid_request())
        }
    }
}

// The replay of the IAM deletions and revocation boundaries to one peer site.
struct PeerReplay<'a> {
    site: &'a SiteReplicationSys,
    peer_id: &'a str,
    client: SiteClient,
    items: &'a [IamReplicationItem],
    known_revisions: &'a HashMap<String, IamRevision>,
}

impl PeerReplay<'_> {
    async fn run(&self) -> Result<()> {
        let (status, outcome) = execute_iam_revision_request(&self.client, None).await;
        outcome?;
        let mut progress = self.site.iam_revision_progress.lock().get(self.peer_id).cloned().unwrap_or_default();
        progress.observe_peer(&status);
        let pending = self.pending_items(&mut progress);
        let outcome = self.send_batches(&pending, &mut progress).await;
        self.site.iam_revision_progress.lock().insert(self.peer_id.to_string(), progress);
        outcome
    }

    // The items the peer has not acknowledged yet.
    fn pending_items(&self, progress: &mut IamRevisionProgress) -> Vec<IamReplicationItem> {
        let pending = self.items.iter().filter(|item| {
            let (path, version) = iam_replication_marker(item);
            progress.acknowledged.get(&path) != Some(&version)
        }).cloned().collect();
        // Acknowledgements are only a replay optimization, never GC proof.
        progress.acknowledged.retain(|path, _| self.known_revisions.contains_key(path));
        pending
    }

    async fn send_batches(&self, pending: &[IamReplicationItem], progress: &mut IamRevisionProgress) -> Result<()> {
        let mut failures: Vec<Option<Error>> = Vec::new();
        for batch in pending.chunks(MAX_IAM_REVISION_BATCH) {
            let request = IamRevisionBatch { version: IAM_REVISION_PROTOCOL, items: batch.to_vec() };
            let (status, outcome) = execute_iam_revision_request(&self.client, Some(&request)).await;
            match outcome {
                // The peer failed the call, not only some items of the batch: stop here.
                Err(err) if s3lite_errkit::find::<_, IamRevisionBatchError>(&err).is_none() => {
                    failures.push(Some(err));
                    break;
                }
                Err(err) => failures.push(Some(err)),
                Ok(()) => {
                    progress.observe_peer(&status);
                    progress.acknowledged.extend(batch.iter().map(iam_replication_marker));
                }
            }
        }
        s3lite_errkit::ErrorSet::join(failures).map_or(Ok(()), Err)
    }
}

/// Install the site replication system into the process state (the composition root and the test beds call this once the
/// state is built): the slot holds the disabled answers until then.
pub fn install_site_replication(app: &'static AppState) {
    let system = Arc::new(SiteReplicationSys::default());
    system.set_deps(SrDeps::of(app));
    *app.repl.site_replication_sys.write() = Some(system);
}

/// The concrete site replication system installed in the state (test beds set its fields); panics when none is installed.
pub fn site_replication_system(repl: &ReplState) -> &SiteReplicationSys {
    repl.site_replication_sys.hub_as_any().downcast_ref::<SiteReplicationSys>().expect("the site replication system is installed (install_site_replication)")
}

s3lite_service_core::impl_hub_any!(SiteReplicationSys);
