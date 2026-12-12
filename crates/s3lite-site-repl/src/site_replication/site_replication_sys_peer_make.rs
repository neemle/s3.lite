use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use s3lite_iam::IamStoreSlots;
use crate::{
    BucketAlreadyExists, BucketExists, DeleteBucketOptions, ENABLED_BUCKET_OBJECT_LOCK_CONFIG,
    ERR_SR_NOT_ENABLED, GLOBAL_CONTEXT, IAM_REVISION_PROTOCOL, IamReplicationItem,
    IamRevisionBatch, IamRevisionError, MakeBucketOptions, ObjectLayer, ReplState, SrState,
    admin_types, enable_peer_bucket_versioning, execute_iam_revision_request,
    iam_deletion_path, iam_replication_error, load_bucket_metadata_parse, load_iam_revision,
    lock_bucket_metadata, rebase_bucket_config_defaults, repl_log_if, time_is_zero,
    with_iam_replication_time, wrap_sr_err,
};
use anyhow::anyhow;
use std::collections::HashMap;
use std::sync::Arc;
use futures::FutureExt;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::equal_site::check_bucket_create_not_stale;
use crate::site_replication::constants::{CONFIGURE_REPLICATION, MAKE_BUCKET_WITH_VERSION, REPLICATE_IAM_ITEM};
use crate::site_replication::peer_replication_setup::PeerReplicationSetup;

impl SiteReplicationSys {
/// The failure of the make bucket handler as the peer gets it.
    pub(super) fn make_bucket_failure(&self, error: anyhow::Error) -> anyhow::Error {
        wrap_sr_err(self.annotate_err(MAKE_BUCKET_WITH_VERSION, Err(error)).unwrap_err()).into()
    }

/// PeerBucketMakeWithVersioningHandler - creates bucket and enables versioning.
    pub async fn peer_bucket_make_with_versioning_handler(&self, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let obj_api = self.object_layer()?;

        self.create_bucket_if_absent(&obj_api, bucket, &options).await.map_err(|error| self.make_bucket_failure(error))?;
        let (_lock_ctx, unlock) = lock_bucket_metadata(self.deps().app, &GLOBAL_CONTEXT, &obj_api, bucket).await.map_err(|error| self.make_bucket_failure(error))?;
        let result = self.enable_bucket_versioning_metadata(&obj_api, bucket, &options).await;
        unlock();
        result.map_err(|error| self.make_bucket_failure(error))?;

        // Load updated bucket metadata into memory as new metadata updated.
        self.deps().notification_sys().load_bucket_metadata(&GLOBAL_CONTEXT, bucket).await;
        Ok(())
    }

pub(super) async fn create_bucket_if_absent(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, options: &MakeBucketOptions) -> Result<()> {
        // A create older than the local deletion tombstone is a replay: it must not resurrect the bucket (upstream #241).
        check_bucket_create_not_stale(obj_api, bucket, options.created_at).await?;
        match obj_api.make_bucket(&GLOBAL_CONTEXT, bucket, options.clone()).await {
            Ok(()) => Ok(()),
            // Check if this is a bucket exists error.
            Err(error) if s3lite_errkit::find::<_, BucketExists>(&error).is_some() || s3lite_errkit::find::<_, BucketAlreadyExists>(&error).is_some() => Ok(()),
            Err(error) => Err(error),
        }
    }

/// Turns versioning (and, when asked, object lock) on in the metadata of a bucket that is being created or adopted.
    pub(super) async fn enable_bucket_versioning_metadata(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, options: &MakeBucketOptions) -> Result<()> {
        let mut metadata = load_bucket_metadata_parse(self.deps().app, &GLOBAL_CONTEXT, obj_api, bucket, true).await?;
        let old_created = metadata.created;
        metadata.set_created_at(options.created_at);
        rebase_bucket_config_defaults(&mut metadata, old_created);

        let lock_enabled_for_versioning = options.lock_enabled || !metadata.object_lock_config_xml.is_empty();
        // The only failure of it is the serialization of a versioning configuration, which cannot fail.
        enable_peer_bucket_versioning(&mut metadata, lock_enabled_for_versioning).unwrap_or_default();
        if options.lock_enabled && metadata.object_lock_config_xml.is_empty() {
            // The time of the lock is never zero here: it was defaulted to the creation time by the load, or by the rebase
            // above when the creation time changed, and `set_created_at` leaves the creation time non-zero.
            metadata.object_lock_config_xml = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.to_vec();
        }
        self.deps().bucket_metadata_sys().save_metadata(&GLOBAL_CONTEXT, obj_api, &mut metadata).await
    }

/// PeerBucketConfigureReplHandler - configures replication remote and
    /// replication rules to all other peers for the local bucket.
    pub async fn peer_bucket_configure_repl_handler(&self, replication: &ReplState, bucket: &str) -> Result<()> {
        let deps = self.deps();
        let state = self.clone_state();
        let creds = state.get_peer_creds(deps.iam).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;

        // Creates a bucket remote and sets up a bucket replication rule for each peer.
        let mut err_map: HashMap<String, Result<()>> = HashMap::with_capacity(state.peers.len());
        for (deployment_id, peer) in state.peers.iter().filter(|(deployment_id, _)| **deployment_id != self.deployment_id()) {
            let setup = PeerReplicationSetup { repl: replication, deps, state: &state, creds: &creds, bucket, deployment_id, peer };
            err_map.insert(deployment_id.clone(), setup.configure().await);
        }
        state.to_error_from_err_map(&err_map, CONFIGURE_REPLICATION)
    }

/// PeerBucketDeleteHandler - deletes bucket on local in response to a delete
    /// bucket request from a peer.
    pub async fn peer_bucket_delete_handler(&self, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        if !self.is_enabled() {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }

        let obj_api = self.object_layer()?;

        if let Some(dns) = self.deps().dns_config().as_ref() {
            dns.delete(bucket).await?;
        }
        if let Err(error) = obj_api.delete_bucket(&GLOBAL_CONTEXT, bucket, options).await {
            self.restore_bucket_dns_entry(bucket).await;
            return Err(error);
        }

        self.deps().notification_sys().delete_bucket_metadata(&GLOBAL_CONTEXT, bucket).await;

        Ok(())
    }

pub(super) async fn restore_bucket_dns_entry(&self, bucket: &str) {
        let Some(dns) = self.deps().dns_config().as_ref() else {
            return;
        };
        if let Err(error) = dns.put(bucket).await {
            repl_log_if(&GLOBAL_CONTEXT, anyhow!("Unable to restore bucket DNS entry {error}, please fix it manually"), &[]);
        }
    }

/// IAMChangeHook - called when IAM items need to be replicated to peer clusters.
    /// This includes named policy creation, policy mapping changes and service
    /// account changes.
    ///
    /// All policies are replicated.
    ///
    /// Policy mappings are only replicated when they are for LDAP users or groups
    /// (as an external IDP is always assumed when SR is used). In the case of
    /// OpenID, such mappings are provided from the IDP directly and so are not
    /// applicable here.
    ///
    /// Service accounts are replicated as long as they are not meant for the root
    /// user.
    ///
    /// STS accounts are replicated, but only if the session token is verifiable
    /// using the local cluster's root credential.
    pub async fn iam_change_hook(&self, mut item: admin_types::SRIAMItem) -> Result<()> {
        // The IAM item has already been applied to the local cluster at this
        // point, and only needs to be updated on all remote peer clusters.

        // What is sent is read from storage before the lock is taken: loading
        // an identity asks whether site replication is enabled, and a read lock
        // asked for a second time behind a waiting writer is never granted.
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        if !self.stamp_deletion_time(&mut item).await? {
            return Ok(());
        }

        let (versioned, replication_item_result) = self.replication_item(&GLOBAL_CONTEXT, item).await;
        if let Err(error) = replication_item_result {
            return if s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate) { Ok(()) } else { Err(error) };
        }
        self.send_iam_item_to_peers(&state, &versioned).await
    }

/// Gives a deletion item the time of its revision; `false` when a concurrent recreation has already superseded the delete.
    pub(super) async fn stamp_deletion_time(&self, item: &mut admin_types::SRIAMItem) -> Result<bool> {
        let path = iam_deletion_path(item);
        if path.is_empty() {
            return Ok(true);
        }
        let revision = load_iam_revision(&GLOBAL_CONTEXT, self.deps().iam.store().iam_storage_api.as_ref(), &path).await?;
        let is_identity_item = item.type_ == admin_types::SRIAM_ITEM_IAM_USER || item.type_ == admin_types::SRIAM_ITEM_GROUP_INFO;
        if !revision.deleted && (!is_identity_item || time_is_zero(&revision.revoked_before)) {
            return Ok(false);
        }
        item.updated_at = if revision.deleted { revision.timestamp() } else { revision.revoked_before };
        Ok(true)
    }

pub(super) async fn send_iam_item_to_peers(&self, state: &SrState, versioned: &IamReplicationItem) -> Result<()> {
        let deps = self.deps();
        let conc_result = state
            .conc_do(
                deps.repl,
                None,
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    async move {
                        let site_client = state.get_site_client(deps, &deployment_id).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
                        let batch = IamRevisionBatch { version: IAM_REVISION_PROTOCOL, items: vec![versioned.clone()] };
                        let (_, result) = execute_iam_revision_request(&site_client, Some(&batch)).await;
                        state.annotate_peer_err(&peer.name, REPLICATE_IAM_ITEM, result)
                    }
                    .boxed()
                }),
                REPLICATE_IAM_ITEM,
            )
            .await;
        conc_result
    }

/// PeerAddPolicyHandler - copies IAM policy to local. A nil policy argument,
    /// causes the named policy to be deleted.
    pub async fn peer_add_policy_handler(&self, policy_name: &str, new_policy: Option<policy::Policy>, updated_at: Timestamp) -> Result<()> {
        let ctx = with_iam_replication_time(&GLOBAL_CONTEXT, updated_at);
        let iam_sys = &self.deps().iam_sys();
        // skip overwrite of local update if peer sent stale info
        if !time_is_zero(&updated_at) && self.deps().iam.store().get_policy_doc(policy_name).is_ok_and(|existing| existing.update_date > updated_at) {
            return Ok(());
        }
        let result: Result<()> = match new_policy {
            None => iam_sys.delete_policy(&ctx, policy_name, true).await,
            // A built-in definition is never written (every server has its own built in, and the ones here name S3 Tables
            // resources, which keep the original server from loading any identity). It says that there is no override: with
            // a time, older overrides are removed and that removal is kept, ordered like any other; without one it is the
            // default nobody has changed, older than everything stored.
            Some(new_policy) if is_built_in(policy_name, &new_policy) && time_is_zero(&updated_at) => Ok(()),
            Some(new_policy) if is_built_in(policy_name, &new_policy) => iam_sys.delete_policy(&ctx, policy_name, true).await,
            Some(new_policy) => iam_sys.set_policy(&ctx, policy_name, new_policy).await.map(|_| ()),
        };
        result.or_else(|error| iam_replication_error(error).map_or(Ok(()), Err))
    }
}

fn is_built_in(policy_name: &str, policy: &policy::Policy) -> bool {
    policy::DEFAULT_POLICIES.iter().any(|canned| canned.name == policy_name && canned.definition == *policy)
}
