use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{bandwidth, replication};
use crate::internal::crypto;
use s3lite_types::reloc::replication::MIN_LARGE_OBJ_SIZE;
use crate::bucket_replication::constants::{REPLICATE_ALL, REPLICATE_METADATA, REPLICATE_NONE, THROTTLE_DEADLINE};
use crate::bucket_replication::replication_replicate::{mark_offline_when_down, resync_timestamp, send_not_tracked};
use crate::bucket_replication::head_outcome::HeadOutcome;
use crate::bucket_replication::target_comparison::TargetComparison;
use crate::bucket_replication::metadata_copy::MetadataCopy;

/// Replication of one object version to one remote target: the per target part of an object replication.
pub struct TargetReplication<'a> {
    pub(super) app: &'static AppState,
    pub(super) ctx: &'a Ctx,
    pub(super) object_api: Arc<dyn ObjectLayer>,
    pub(super) info: &'a ReplicateObjectInfo,
    pub(super) target: &'a TargetClient,
    pub(super) started: std::time::Instant,
    pub(super) result: ReplicatedTargetInfo,
    /// The deadline context of a small object sent to a throttled target, cancelled when the replication ends.
    pub(super) throttle: Option<Ctx>,
    /// Set once the data is about to be sent: only then the duration and the resync stamp are recorded.
    pub(super) attempted: bool,
}

impl<'a> TargetReplication<'a> {
    pub fn new(app: &'static AppState, ctx: &'a Ctx, object_api: Arc<dyn ObjectLayer>, info: &'a ReplicateObjectInfo, target: &'a TargetClient) -> Self {
        let result = ReplicatedTargetInfo {
            size: info.actual_size,
            arn: target.arn.clone(),
            prev_replication_status: info.target_replication_status(&target.arn),
            replication_status: replication::FAILED.clone(),
            op_type: info.op_type,
            endpoint: target.endpoint_url().host,
            secure: target.endpoint_url().scheme == "https",
            ..Default::default()
        };
        Self { app, ctx, object_api, info, target, started: std::time::Instant::now(), result, throttle: None, attempted: false }
    }

    /// replicateObject replicates object data for specified version of the object to destination bucket
    /// The source object is then updated to reflect the replication status.
    pub async fn replicate_object(mut self) -> ReplicatedTargetInfo {
        self.result.replication_action = REPLICATE_ALL;
        let status = self.info.target_replication_status(&self.target.arn);
        if self.resync_settled(&status) || self.target_is_offline("replication-target-offline") {
            return self.result;
        }
        let Some(mut source) = self.open_source().await else {
            return self.result;
        };
        self.send_new(&mut source).await;
        self.finish(source)
    }

    /// replicateAll replicates metadata for specified version of the object to destination bucket
    /// if the destination version is missing it automatically does fully copy as well.
    /// The source object is then updated to reflect the replication status.
    pub async fn replicate_all(mut self) -> ReplicatedTargetInfo {
        // set defaults for replication action based on operation being performed - actual
        // replication action can only be determined after stat on remote. This default is
        // needed for updating replication metrics correctly when target is offline.
        self.result.replication_action = REPLICATE_METADATA;
        if self.target_is_offline("replication-target-offline-heal") {
            return self.result;
        }
        let Some(mut source) = self.open_source().await else {
            return self.result;
        };
        self.heal_target(&mut source).await;
        self.finish(source)
    }

    async fn send_new(&mut self, source: &mut GetObjectReader) {
        let object = source.obj_info.clone();
        // make sure we have the latest metadata for metrics calculation
        self.result.prev_replication_status = object.target_replication_status(&self.target.arn);
        // Set the encrypted size for SSE-C objects
        let size = if crypto::SSEC.is_encrypted(&object.user_defined) { Some(object.size) } else { self.actual_size(&object) };
        let Some(size) = size else {
            return;
        };
        if !self.has_target_bucket(&object) {
            return;
        }
        self.attempted = true;
        self.result.replication_status = replication::COMPLETED.clone();
        self.result.size = size;
        self.put_object(source, &object, size).await;
    }

    async fn heal_target(&mut self, source: &mut GetObjectReader) {
        let object = source.obj_info.clone();
        // make sure we have the latest metadata for metrics calculation
        let status = object.target_replication_status(&self.target.arn);
        self.result.prev_replication_status = status.clone();
        // use latest ObjectInfo to check if previous replication attempt succeeded
        if self.resync_settled(&status) {
            return;
        }
        let Some(actual_size) = self.actual_size(&object) else {
            return;
        };
        // Set the encrypted size for SSE-C objects
        let size = if crypto::SSEC.is_encrypted(&object.user_defined) { object.size } else { actual_size };
        if !self.has_target_bucket(&object) {
            return;
        }
        self.attempted = true;
        let Some(action) = self.compare_with_target(&object).await else {
            return;
        };
        self.result.replication_status = replication::COMPLETED.clone();
        self.result.size = size;
        self.result.replication_action = action;
        if action == REPLICATE_ALL {
            self.put_object(source, &object, size).await;
        } else if let Err(error) = MetadataCopy::new(self.ctx, self.info, self.target, &object).run().await {
            self.result.replication_status = replication::FAILED.clone();
            self.result.err = Some(Arc::new(error));
        }
    }

    /// The action the target needs; none when it needs nothing, or when it answered with an error (kept in the result).
    async fn compare_with_target(&mut self, object: &ObjectInfo) -> Option<ReplicationAction> {
        match TargetComparison::new(self.app, self.ctx, self.info, self.target, object).decide().await {
            HeadOutcome::Apply(action) => Some(action),
            HeadOutcome::InSync { recorded } => {
                self.result.replication_status = replication::COMPLETED.clone();
                if recorded {
                    self.result.replication_action = REPLICATE_NONE;
                }
                None
            }
            HeadOutcome::Rejected(error) => {
                self.result.err = Some(Arc::new(error));
                None
            }
        }
    }

    /// Sends the data of `object` to the target, as one PUT or as a multipart upload.
    async fn put_object(&mut self, source: &mut GetObjectReader, object: &ObjectInfo, size: i64) {
        let (put_options, multipart) = match put_replication_opts(self.app.host_ports(), self.ctx, &self.target.storage_class, object).await {
            Ok(options) => options,
            Err(error) => return self.options_failed(object, error),
        };
        // use core client to avoid doing multipart on PUT
        let core = s3c::Core { client: self.target.client.clone() };
        let mut reader = self.monitored_reader(source, object, &put_options);
        let failure = if multipart {
            let target = UploadTarget { config: self.app.host_ports(), ctx: self.ctx, core: &core, bucket: &self.target.bucket, object: &self.info.name };
            MultipartReplication::new(target, object, put_options).replicate(&mut reader).await.err()
        } else {
            core.put_object(self.ctx, s3lite_s3client::ObjectUpload::new(&self.target.bucket, &self.info.name, &mut reader, size), s3lite_s3client::PayloadChecksums::new("", ""), put_options).await.err()
        };
        self.record_upload(object, failure);
    }

    /// The source data as the reader of the bandwidth monitor; a small object sent to a throttled target gets a deadline.
    fn monitored_reader(&mut self, source: &mut GetObjectReader, object: &ObjectInfo, put_options: &s3c::PutObjectOptions) -> bandwidth::MonitoredReader {
        let header_size: usize = put_options.header().iter().map(|(name, value)| name.len() + value.len()).sum();
        let options = bandwidth::MonitorReaderOptions {
            bucket_options: bandwidth::BucketOptions {
                name: self.info.bucket.clone(),
                replication_arn: self.target.arn.clone(),
                ..Default::default()
            },
            header_size: header_size as isize,
            ..Default::default()
        };
        let mut reader_ctx = self.ctx.clone();
        if self.app.repl.bucket_monitor.is_throttled(&self.info.bucket, &self.target.arn) && object.size < MIN_LARGE_OBJ_SIZE {
            reader_ctx = self.ctx.with_timeout(THROTTLE_DEADLINE);
            self.throttle = Some(reader_ctx.clone());
        }
        bandwidth::new_monitored_reader(reader_ctx.to_token(), self.app.repl.bucket_monitor.as_ref().expect("nil globalBucketMonitor"), Box::new(GrAsyncRead::new(source)), options)
    }

    fn options_failed(&mut self, object: &ObjectInfo, error: Error) {
        // The result was primed Completed; a failure to build the write options means nothing
        // reached the target, so mark it Failed and carry the error instead of reporting a phantom success.
        self.result.replication_status = replication::FAILED.clone();
        repl_log_if(self.ctx, anyhow!("failed to set replicate options for object {}/{}({}) (target {}) err:{}", self.info.bucket, object.name, object.version_id, self.target.endpoint_url(), error), &[]);
        self.result.err = Some(Arc::new(error));
        self.report_not_tracked(object.clone());
    }

    fn record_upload(&mut self, object: &ObjectInfo, failure: Option<Error>) {
        self.result.err = failure.map(Arc::new);
        let Some(error) = self.result.err.clone() else {
            return;
        };
        if s3c::to_error_response(&error).code != "PreconditionFailed" {
            self.result.replication_status = replication::FAILED.clone();
            repl_log_if(self.ctx, anyhow!("unable to replicate for object {}/{}({}) to target {}: {}", self.info.bucket, object.name, object.version_id, self.target.endpoint_url(), error), &[]);
        }
        mark_offline_when_down(&self.app.repl, self.target, &error);
    }

    /// The source version, read for the replication; none (reported) when it cannot be read.
    async fn open_source(&self) -> Option<GetObjectReader> {
        let info = self.info;
        let options = ObjectOptions {
            version_id: info.version_id.clone(),
            versioned: self.app.buckets.bucket_versioning_sys.prefix_enabled(&info.bucket, &info.name).await,
            version_suspended: self.app.buckets.bucket_versioning_sys.prefix_suspended(&info.bucket, &info.name).await,
            replication_request: true,
            ..Default::default()
        };
        let request = ReadRequest { rs: None, headers: ::http::HeaderMap::new() };
        match ObjectLayer::get_object_n_info(&self.object_api, self.ctx, ObjectRef::new(&info.bucket, &info.name), request, options).await {
            Ok(reader) => Some(reader),
            Err(error) => {
                if !is_err_version_not_found(&error) && !is_err_object_not_found(&error) {
                    let object = info.to_object_info();
                    repl_log_if(self.ctx, anyhow!("unable to replicate to target {} for {}/{}({}): {}", self.target.endpoint_url(), info.bucket, info.name, object.version_id, error), &[]);
                    self.report_not_tracked(object);
                }
                None
            }
        }
    }

    /// Whether an earlier replication of the version is complete and the resync has nothing left to do for the target.
    fn resync_settled(&mut self, status: &replication::StatusType) -> bool {
        let resync = &self.info.existing_obj_resync;
        let settled = *status == *replication::COMPLETED && !resync.empty() && !resync.must_resync_target(&self.target.arn);
        if settled {
            self.result.replication_status = replication::COMPLETED.clone();
            self.result.replication_resynced = true;
        }
        settled
    }

    pub(super) fn target_is_offline(&self, log_id: &str) -> bool {
        if !self.app.repl.bucket_target_sys.is_offline(&self.target.endpoint_url()) {
            return false;
        }
        repl_log_once_if(self.ctx, anyhow!("remote target is offline for bucket:{} arn:{} retry:{}", self.info.bucket, self.target.arn, self.info.retry_count), &format!("{log_id}{}", self.target.arn), &[]);
        self.report_not_tracked(self.info.to_object_info());
        true
    }

    /// The size the target gets; none (reported) when the stored size of the object cannot be told.
    fn actual_size(&self, object: &ObjectInfo) -> Option<i64> {
        match object.get_actual_size() {
            Ok(size) => Some(size),
            Err(error) => {
                repl_log_if(self.ctx, error, &[]);
                self.report_not_tracked(object.clone());
                None
            }
        }
    }

    fn has_target_bucket(&self, object: &ObjectInfo) -> bool {
        if !self.target.bucket.is_empty() {
            return true;
        }
        repl_log_if(self.ctx, anyhow!("unable to replicate object {}({}) to {}, target bucket is missing", object.name, object.version_id, self.target.endpoint_url()), &[]);
        self.report_not_tracked(object.clone());
        false
    }

    pub(super) fn report_not_tracked(&self, object: ObjectInfo) {
        send_not_tracked(self.app, &self.info.bucket, object);
    }

    /// The deferred part of the replication: records how long it took and the resync stamp, releases the
    /// deadline context and closes the source reader.
    pub(super) fn finish(mut self, mut source: GetObjectReader) -> ReplicatedTargetInfo {
        if self.attempted {
            let resynced = self.result.replication_status == *replication::COMPLETED && self.info.op_type == replication::EXISTING_OBJECT_REPLICATION_TYPE && !self.target.reset_id.is_empty();
            if resynced {
                self.result.resync_timestamp = resync_timestamp(&self.target.reset_id);
                self.result.replication_resynced = true;
            }
            self.result.duration = self.started.elapsed();
        }
        if let Some(throttle) = self.throttle.take() {
            throttle.cancel();
        }
        let _ = source.close(); // Go ignores the returned error
        self.result
    }
}

#[cfg(test)]
mod tests;
