use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::internal::crypto;
use crate::bucket_replication::constants::{REPLICATE_ALL, REPLICATE_NONE};
use crate::bucket_replication::replication_replicate::{mark_offline_when_down, send_not_tracked, target_lacks_version};
use crate::bucket_replication::replica_comparison::ReplicaComparison;
use crate::bucket_replication::head_outcome::HeadOutcome;

/// Compares the version of the source with the one of the target, to find out what the target is missing.
pub struct TargetComparison<'a> {
    pub(super) app: &'static AppState,
    pub(super) ctx: &'a Ctx,
    pub(super) info: &'a ReplicateObjectInfo,
    pub(super) target: &'a TargetClient,
    pub(super) source: &'a ObjectInfo,
}

impl<'a> TargetComparison<'a> {
    pub fn new(app: &'static AppState, ctx: &'a Ctx, info: &'a ReplicateObjectInfo, target: &'a TargetClient, source: &'a ObjectInfo) -> Self {
        Self { app, ctx, info, target, source }
    }

    pub async fn decide(&self) -> HeadOutcome {
        let mut options = s3c::StatObjectOptions {
            version_id: self.source.version_id.clone(),
            internal: s3c::AdvancedGetOptions {
                replication_proxy_request: "false".to_string(),
                ..Default::default()
            },
            ..Default::default()
        };
        options.set(xhttp::AMZ_TAG_DIRECTIVE, "ACCESS");
        match self.target.stat_object(self.ctx, &self.target.bucket, &self.info.name, options).await {
            Ok(replica) => self.compare(&replica).await,
            Err(error) => self.head_failed(error),
        }
    }

    pub(super) async fn compare(&self, replica: &s3c::ObjectInfo) -> HeadOutcome {
        let comparison = ReplicaComparison::new(self.source, replica, self.info.op_type);
        let action = comparison.action_for_target(self.ctx, self.target, &self.target.bucket, &self.info.name).await;
        if action != REPLICATE_NONE {
            return HeadOutcome::Apply(action);
        }
        if comparison.null_version_excluded_from_resync() {
            repl_log_if(self.ctx, anyhow!("unable to replicate {}/{} (null). Newer version exists on target {}", self.info.bucket, self.info.name, self.target.endpoint_url()), &[]);
            send_not_tracked(self.app, &self.info.bucket, self.source.clone());
        }
        // object with same VersionID already exists, replication kicked off by
        // PutObject might have completed
        let status = self.source.target_replication_status(&self.target.arn);
        // if metadata is not updated for some reason after replication, such as
        // 503 encountered while updating metadata - make sure to set ReplicationStatus
        // as Completed.
        //
        // Note: Replication Stats would have been updated despite metadata update failure.
        let recorded = status == *replication::PENDING || status == *replication::FAILED || self.info.op_type == replication::EXISTING_OBJECT_REPLICATION_TYPE;
        HeadOutcome::InSync { recorded }
    }

    fn head_failed(&self, error: Error) -> HeadOutcome {
        // The sender holds no customer key, so the target refuses HeadObject on
        // an SSE-C object and the replica cannot be compared. The metadata-only
        // CopyObject that a replicateMetadata action would run then fails on any
        // non-empty object, because the undecryptable source checksum makes the
        // target recompute one and rewrite the data. A full retransmit is the
        // only action that completes.
        if crypto::SSEC.is_encrypted(&self.source.user_defined) && error.to_string().contains(&ERROR_CODES.to_api_err(ERR_SSE_ENCRYPTED_OBJECT).description) {
            return HeadOutcome::Apply(REPLICATE_ALL);
        }
        // if target returns error other than NoSuchKey, defer replication attempt
        mark_offline_when_down(&self.app.repl, self.target, &error);
        let view = object_err_view(&error, &[&self.info.bucket, &self.info.name, &self.source.version_id]);
        if is_err_method_not_allowed(&view) || target_lacks_version(&view) {
            return HeadOutcome::Apply(REPLICATE_ALL);
        }
        repl_log_if(self.ctx, anyhow!("unable to replicate {}/{} ({}). Target ({}) returned {} error on HEAD", self.info.bucket, self.info.name, self.source.version_id, self.target.endpoint_url(), error), &[]);
        send_not_tracked(self.app, &self.info.bucket, self.source.clone());
        HeadOutcome::Rejected(error)
    }
}
