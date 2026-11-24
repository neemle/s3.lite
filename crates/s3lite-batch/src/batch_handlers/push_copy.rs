use crate::prelude::Result;
use crate::{
    BatchJobPrincipal, BatchJobReplicateV1, BatchRotatePools, GetObjectReader,
    MultipartReplication, ObjRef, ObjectInfo, ObjectOptions, ObjectRef, ReadRequest,
    UploadTarget, batch_authoritative_read, is_err_method_not_allowed, object_err_view,
};
use crate::s3_client as s3c;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::batch_handlers::replication_run::ReplicationEnv;
use crate::batch_handlers::batch_object::authorize_all;
use crate::batch_handlers::batch_spawn::batch_replication_opts;
use crate::chain::continue_with;

// The copy of one version from a bucket of this cluster to the remote target.
pub(super) struct PushCopy<'a> {
    pub(super) replication: &'a BatchJobReplicateV1,
    pub(super) env: &'a ReplicationEnv<'a>,
    pub(super) source: &'a ObjectInfo,
    pub(super) principal: BatchJobPrincipal,
    pub(super) retry: bool,
}

impl PushCopy<'_> {
pub(super) fn target_bucket(&self) -> &str {
        &self.replication.target.bucket
    }

fn target_key(&self, name: &str) -> String {
        path_join(&[&self.replication.target.prefix, name])
    }

// A retry avoids copying what the target has already, unless it is an S3 service.
    pub(super) fn retrying(&self) -> bool {
        self.retry && !self.replication.involves_s3()
    }

// The target refuses to stat the version, so a retry cannot learn what it holds.
    async fn stat_not_allowed(&self, key: &str) -> bool {
        let options = s3c::StatObjectOptions {
            version_id: self.source.version_id.clone(),
            internal: s3c::AdvancedGetOptions { replication_proxy_request: "false".to_string(), ..Default::default() },
            ..Default::default()
        };
        match self.env.core.stat_object(self.env.ctx, self.target_bucket(), key, options).await {
            Err(error) => is_err_method_not_allowed(&object_err_view(&error, &[self.target_bucket(), key])),
            Ok(_) => false,
        }
    }

pub(super) async fn already_copied(&self) -> bool {
        let mut options = s3c::GetObjectOptions::default();
        // (Naming the ETag cannot fail: a read that is not conditional only learns less.)
        options.set_match_e_tag(&self.source.e_tag).ok();
        let stat = self.env.core.stat_object(self.env.ctx, self.target_bucket(), &self.target_key(&self.source.name), options).await;
        stat.is_ok()
    }

pub(super) async fn replicate_delete(&self) -> Result<()> {
        authorize_all(&self.principal, self.replication.push_authz_requests(self.source)).await?;
        let key = self.target_key(&self.source.name);
        if self.retrying() && self.stat_not_allowed(&key).await {
            return Ok(());
        }
        let involves_s3 = self.replication.involves_s3();
        let marker_version = !involves_s3 && self.source.version_purge_status.empty() && !self.source.version_id.is_empty();
        let options = s3c::RemoveObjectOptions {
            version_id: if involves_s3 { String::new() } else { self.source.version_id.clone() },
            internal: s3c::AdvancedRemoveOptions {
                replication_delete_marker: marker_version,
                replication_m_time: self.source.mod_time,
                replication_status: s3c::REPLICATION_STATUS_REPLICA,
                replication_request: true, // always set this to distinguish between a mirroring client replication and serverside
                ..Default::default()
            },
            ..Default::default()
        };
        self.env.core.remove_object(self.env.ctx, self.target_bucket(), &key, options).await
    }

pub(super) async fn copy_object(&self) -> Result<()> {
        let buckets = &self.env.actor.app.buckets;
        let (bucket, object) = (&self.replication.source.bucket, &self.source.name);
        let options = ObjectOptions {
            version_id: self.source.version_id.clone(),
            versioned: buckets.bucket_versioning_sys.prefix_enabled(bucket, object).await,
            version_suspended: buckets.bucket_versioning_sys.prefix_suspended(bucket, object).await,
            ..Default::default()
        };
        let request = ReadRequest { rs: None, headers: ::http::HeaderMap::new() };
        let mut reader = self.env.api.get_object_n_info(self.env.ctx, ObjectRef::new(bucket, object), request, options).await?;
        let sent = self.send(&mut reader).await;
        let _ = reader.close();
        sent
    }

pub(super) async fn send(&self, reader: &mut GetObjectReader) -> Result<()> {
        let (ctx, app) = (self.env.ctx, self.env.actor.app);
        let opened = reader.obj_info.clone();
        // Authorize the version as it is read, with the metadata of all its
        // copies.
        let at = ObjRef { bucket: &self.replication.source.bucket, object: &self.source.name };
        let logical = batch_authoritative_read(app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), ctx, at, opened.clone()).await;
        // What is sent comes from the opened copy; both it and the version as
        // all copies describe it must be authorized.
        let requests = logical.map(|logical| {
            let mut requests = self.replication.push_authz_requests(&opened);
            requests.extend(self.replication.push_authz_requests(&logical));
            requests
        });
        continue_with(requests, |requests| authorize_all(&self.principal, requests)).await?;

        // (The size of a version that was just authorized is read from its own metadata.)
        let opened_ref = &opened;
        let planned = continue_with(opened.get_actual_size(), |size| async move { batch_replication_opts(app.host_ports(), ctx, opened_ref).await.map(|(options, is_multipart)| (size, options, is_multipart)) }).await;
        let (size, mut options, is_multipart) = planned?;
        if self.replication.involves_s3() {
            options.internal = s3c::AdvancedPutOptions::default();
        }
        let key = self.target_key(&opened.name);
        if is_multipart {
            let target = UploadTarget { config: app.host_ports(), ctx, core: self.env.core, bucket: self.target_bucket(), object: &key };
            return MultipartReplication::new(target, &opened, options).replicate(reader).await;
        }
        let upload = s3c::ObjectUpload::new(self.target_bucket(), &key, reader, size);
        self.env.core.put_object(ctx, upload, s3c::PayloadChecksums::new("", ""), options).await?;
        Ok(())
    }
}
