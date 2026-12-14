//! A replicated bucket delete: what a site does when a peer asks for one, and how the site that committed one tells its
//! peers until they all heard it. Nothing here infers a delete from the status of the sites.
use crate::prelude::Result;
use crate::{
    BucketNotFound, BucketOptions, ConfigError, DeleteBucketOptions, GLOBAL_CONTEXT, ObjectLayer, SrBucketDelete, SrState,
    admin_types, get_sr_bucket_delete_op, invalid_request, read_config, save_config, time_from_pb, wrap_sr_err,
};
use futures::FutureExt;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::constants::DELETE_BUCKET;
use crate::site_replication::err_sr::error_matches;

impl SiteReplicationSys {
    /// The delete a peer asks for: it names the bucket it means, and belongs to the site group of this site.
    async fn received_delete(&self, request: &pb::BucketOpRequest) -> Result<SrBucketDelete> {
        let time = |at: &Option<pb::Time>| at.clone().map_or_else(Timestamp::epoch, |at| time_from_pb(Some(at)));
        let record = SrBucketDelete {
            scope: request.scope.clone(),
            target_created_at: time(&request.target_created_at),
            deleted_at: time(&request.deleted_at),
            retry: false,
        };
        let complete = !record.is_local() && record.deleted_at > record.target_created_at;
        if request.force_create || !complete || record.scope != self.bucket_delete_scope().await? {
            return Err(invalid_request());
        }
        Ok(record)
    }

    /// Removes the bucket the peer names when it is the one here and holds nothing.
    pub(super) async fn peer_conditional_bucket_delete(&self, obj_api: &Arc<dyn ObjectLayer>, request: &pb::BucketOpRequest) -> Result<()> {
        if !self.is_enabled() {
            return Err(invalid_request());
        }
        let record = self.received_delete(request).await?;
        let bucket = request.bucket.as_str();
        let lock = obj_api.new_ns_lock(obj_api.sys_dirs().tmp(), &[&format!("{bucket}.lck")]);
        let held = lock.get_lock(&GLOBAL_CONTEXT, &self.deps().app.infra.operation_timeout).await?;
        let done = self.delete_under_name_lock(obj_api, bucket, record).await;
        lock.unlock_exclusive(held);
        done
    }

    async fn delete_under_name_lock(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, record: SrBucketDelete) -> Result<()> {
        let physical = BucketOptions { no_metadata: true, ..Default::default() };
        match obj_api.get_bucket_info(&GLOBAL_CONTEXT, bucket, physical).await {
            Ok(_) => {
                let options = DeleteBucketOptions { no_lock: true, sr_delete_op: get_sr_bucket_delete_op(true), sr_delete: Some(record), ..Default::default() };
                self.peer_bucket_delete_handler(bucket, options).await
            }
            Err(error) if s3lite_errkit::find::<_, BucketNotFound>(&error).is_some() => self.remember_delete(obj_api, bucket, &record).await,
            Err(error) => Err(error),
        }
    }

    /// Keeps the newest delete heard of a bucket this site does not have.
    async fn remember_delete(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, record: &SrBucketDelete) -> Result<()> {
        if let Some(previous) = read_delete_record(obj_api, bucket).await?
            && previous.scope == record.scope
            && (record.target_created_at <= previous.deleted_at || record.deleted_at <= previous.deleted_at)
        {
            return Ok(());
        }
        save_config(&GLOBAL_CONTEXT, obj_api, &SrBucketDelete::path(bucket), &serde_json::to_vec(record)?).await
    }

    /// DeleteBucketHook: tells the peers of the delete this site committed and they have not all heard. A force delete
    /// is told as any other: a peer never removes what it holds.
    pub async fn delete_bucket_hook(&self, bucket: &str, _force_delete: bool) -> Result<()> {
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let obj_api = self.object_layer()?;
        let Some(mut record) = self.owed_delete(&obj_api, bucket).await? else {
            return Ok(());
        };
        self.send_bucket_delete(&state, bucket, &record).await?;
        record.retry = false;
        save_config(&GLOBAL_CONTEXT, &obj_api, &SrBucketDelete::path(bucket), &serde_json::to_vec(&record)?).await?;
        self.purge_deleted_bucket(&obj_api, bucket).await;
        Ok(())
    }

    /// The delete still to be told: committed here, of this site group, with the bucket still gone and marked deleted.
    async fn owed_delete(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Result<Option<SrBucketDelete>> {
        let Some(record) = read_delete_record(obj_api, bucket).await?.filter(|record| record.retry) else {
            return Ok(None);
        };
        if record.scope != self.bucket_delete_scope().await? {
            return Ok(None);
        }
        let deleted = BucketOptions { deleted: true, no_metadata: true, ..Default::default() };
        match obj_api.get_bucket_info(&GLOBAL_CONTEXT, bucket, deleted).await {
            Ok(info) if !info.deleted.is_zero() => Ok(Some(record)),
            Ok(_) => Ok(None),
            Err(error) if s3lite_errkit::find::<_, BucketNotFound>(&error).is_some() => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn send_bucket_delete(&self, state: &SrState, bucket: &str, record: &SrBucketDelete) -> Result<()> {
        let deps = self.deps();
        let fields = &delete_fields(record);
        let sent = state
            .conc_do(
                deps.repl,
                None,
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    async move {
                        let site_client = match state.get_site_client(deps, &deployment_id) {
                            Ok(client) => client,
                            Err(error) => return Err(wrap_sr_err(error).into()),
                        };
                        let done = site_client.bucket_ops(bucket, admin_types::SITE_DELETE_BUCKET_BKT_OP, Some(fields)).await;
                        state.annotate_peer_err(&peer.name, DELETE_BUCKET, done)
                    }
                    .boxed()
                }),
                DELETE_BUCKET,
            )
            .await;
        sent
    }
}

/// The identity of a delete as it travels to a peer.
fn delete_fields(record: &SrBucketDelete) -> HashMap<String, String> {
    HashMap::from([
        ("scope".to_string(), record.scope.clone()),
        ("targetCreatedAt".to_string(), record.target_created_at.to_rfc3339_nano()),
        ("deletedAt".to_string(), record.deleted_at.to_rfc3339_nano()),
    ])
}

async fn read_delete_record(obj_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Result<Option<SrBucketDelete>> {
    match read_config(&GLOBAL_CONTEXT, obj_api, &SrBucketDelete::path(bucket)).await {
        Ok(document) => Ok(Some(serde_json::from_slice(&document)?)),
        Err(error) if error_matches(&error, &ConfigError::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}
