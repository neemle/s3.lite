//! PutObjectRetention and GetObjectRetention like the old handlers, plus the steps the legal-hold operations share: the
//! bucket must have object lock enabled, the metadata of the version is changed in place by the object layer under its
//! lock (the callback sees the stored lock state), replication of the change is scheduled and an event announces it. The
//! retention of the request arrives typed; it is checked by the parser that read the XML before.
use crate::convert::ts;
use crate::ctx::Cx;
use crate::delete_multi::require_checksum;
use crate::delete_scope::Scope;
use crate::errors::from_api;
use crate::tagging::Target;
use s3lite_kernel::domain::kernel::amztime::iso8601_format;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, EvalMetadataFn, ObjectOptions};
use s3lite_services::cmd::{
    ErrorCodeMapExt, monotonic_metadata_timestamp, must_replicate, ObjectInfoMustReplicate, PutRetentionRequest,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{auth, event, http as xhttp, logger};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_ACCESS_DENIED, ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION, ERR_MALFORMED_XML, ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION,
};
use s3lite_types::reloc::replication::{OBJECT_LOCK_RETENTION_TIMESTAMP, ReplicateDecision, REPLICATION_STATUS, REPLICATION_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3s::dto::{
    GetObjectRetentionInput, GetObjectRetentionOutput, ObjectLockRetention, ObjectLockRetentionMode, PutObjectRetentionInput,
    PutObjectRetentionOutput, TimestampFormat,
};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

pub(crate) async fn put_object_retention(request: S3Request<PutObjectRetentionInput>) -> S3Result<S3Response<PutObjectRetentionOutput>> {
    let i = &request.input;
    let context = Cx::of("PutObjectRetention", &request, &i.bucket, &i.key)?;
    require_checksum(&context)?;
    let retention = parse(i.retention.as_ref())?;
    let who = caller(&context);
    if let Some(info) = logger::get_req_info(&context.ctx) {
        info.set_tags("retention", &retention.to_string());
    }
    // The object-lock condition keys come from the body: decided before any bucket or object state is read.
    let action = policy::PUT_OBJECT_RETENTION_ACTION;
    let asked = PutRetentionRequest { iam: &context.state.iam, request_head: &context.head, retention: &retention, cred: &who.0, owner: who.1 };
    if !asked.is_action_allowed(action, &i.bucket, &i.key).await {
        return Err(context.deny(ERR_ACCESS_DENIED));
    }
    require_bucket(&context, &i.bucket).await?;
    require_lock(&context, &i.bucket).await?;
    let target = Target::open(context, &i.bucket, &i.key).await?;
    let object_info = target.write_metadata(retention_fn(&target, retention, who)).await?;
    target.settle(event::OBJECT_CREATED_PUT_RETENTION, &object_info).await;
    Ok(S3Response::new(PutObjectRetentionOutput::default()))
}

pub(crate) async fn get_object_retention(request: S3Request<GetObjectRetentionInput>) -> S3Result<S3Response<GetObjectRetentionOutput>> {
    let i = &request.input;
    let context = Cx::of("GetObjectRetention", &request, &i.bucket, &i.key)?;
    require_lock(&context, &i.bucket).await?;
    let target = Target::open(context, &i.bucket, &i.key).await?;
    let object_info = target.read_info().await?;
    let retention = objectlock::get_object_retention_meta(&object_info.user_defined);
    if !retention.mode.valid() {
        return Err(target.cx.deny(ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION));
    }
    target.announce(event::OBJECT_ACCESSED_GET_RETENTION, &object_info).await;
    let shown = ObjectLockRetention {
        mode: Some(ObjectLockRetentionMode::from(retention.mode.to_string())),
        retain_until_date: retention.retain_until_date.time.map(|time| ts(&time)),
    };
    Ok(S3Response::new(GetObjectRetentionOutput { retention: Some(shown) }))
}

/// The credentials and ownership the request was authenticated with.
fn caller(context: &Cx) -> (auth::Credentials, bool) {
    logger::get_req_info(&context.ctx).map(|info| (info.cred.get(), info.owner.get())).unwrap_or_default()
}

/// The retention of the request through the parser of the stored form: mode and date must come together and the date must
/// lie in the future; an empty retention clears it.
fn parse(retention: Option<&ObjectLockRetention>) -> S3Result<objectlock::ObjectRetention> {
    let xml = retention_xml(retention);
    objectlock::parse_object_retention(&mut xml.as_bytes()).map_err(|error| {
        let mut api = ERROR_CODES.to_api_err(ERR_MALFORMED_XML);
        api.description = error.to_string();
        from_api(api)
    })
}

fn retention_xml(retention: Option<&ObjectLockRetention>) -> String {
    let Some(retained) = retention else { return String::new() };
    let mut xml = String::from("<Retention>");
    if let Some(mode) = &retained.mode {
        xml += &format!("<Mode>{}</Mode>", escaped(mode.as_str()));
    }
    if let Some(date) = &retained.retain_until_date {
        let mut text = Vec::new();
        if date.format(TimestampFormat::DateTime, &mut text).is_ok() {
            xml += &format!("<RetainUntilDate>{}</RetainUntilDate>", String::from_utf8_lossy(&text));
        }
    }
    xml + "</Retention>"
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The bucket must exist (the old handlers asked for it before anything else).
pub(crate) async fn require_bucket(context: &Cx, bucket: &str) -> S3Result<()> {
    context.objects.get_bucket_info(&context.ctx, bucket, BucketOptions::default()).await.map(|_| ()).map_err(|error| context.fail(&error))
}

/// Object lock must be enabled on the bucket.
pub(crate) async fn require_lock(context: &Cx, bucket: &str) -> S3Result<()> {
    let locks = context.state.buckets.bucket_object_lock_sys.get_value(bucket).await.unwrap_or_default();
    if locks.lock_enabled { Ok(()) } else { Err(context.deny(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION)) }
}

/// The metadata callback of a retention change: the stored retention decides whether the new one may replace it, then the
/// mode and date are stored with a monotonic timestamp and the replication decision.
fn retention_fn(target: &Target, retention: objectlock::ObjectRetention, who: (auth::Credentials, bool)) -> EvalMetadataFn {
    let (scope, options) = (Scope::new(&target.cx, &target.bucket, &target.key), target.opts.clone());
    Arc::new(move |mut oi: ObjectInfo, _gerr: Option<anyhow::Error>| {
        let (scope, options, retention, who) = (scope.clone(), options.clone(), retention.clone(), who.clone());
        Box::pin(async move {
            let asked = PutRetentionRequest { iam: &scope.state.iam, request_head: &scope.head, retention: &retention, cred: &who.0, owner: who.1 };
            if let Err(error) = asked.enforce_bypass(&scope.ctx, &oi).await {
                return (oi, ReplicateDecision::default(), Some(error));
            }
            apply_retention(&mut oi, &retention);
            stamp(&mut oi, OBJECT_LOCK_RETENTION_TIMESTAMP);
            let dsc = scope.mark_replication(&mut oi, &options).await;
            (oi, dsc, None)
        })
    })
}

fn apply_retention(oi: &mut ObjectInfo, retention: &objectlock::ObjectRetention) {
    let (mode, until) = (xhttp::AMZ_OBJECT_LOCK_MODE.to_lowercase(), xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase());
    if retention.mode.valid() {
        oi.user_defined.insert(mode, retention.mode.to_string());
        oi.user_defined.insert(until, iso8601_format(retention.retain_until_date.time.unwrap_or_default()));
    } else {
        oi.user_defined.insert(mode, String::new());
        oi.user_defined.insert(until, String::new());
    }
}

/// The time of this lock change, never earlier than the one stored (replicas order changes by it).
pub(crate) fn stamp(oi: &mut ObjectInfo, name: &str) {
    let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{name}");
    let previous = oi.user_defined.get(&key).cloned().unwrap_or_default();
    oi.user_defined.insert(key, monotonic_metadata_timestamp(&utc_now().to_rfc3339_nano(), &previous));
}

impl Scope {
    /// The replication decision for a metadata change; a selected object gets its pending replication status.
    pub(crate) async fn mark_replication(&self, oi: &mut ObjectInfo, options: &ObjectOptions) -> ReplicateDecision {
        let mopts = oi.get_must_replicate_options(replication::METADATA_REPLICATION_TYPE, options);
        let dsc = must_replicate(self.state, &self.ctx, &self.bucket, &self.key, mopts).await;
        if dsc.replicate_any() {
            let prefix = RESERVED_METADATA_PREFIX_LOWER;
            oi.user_defined.insert(format!("{prefix}{REPLICATION_TIMESTAMP}"), utc_now().to_rfc3339_nano());
            oi.user_defined.insert(format!("{prefix}{REPLICATION_STATUS}"), dsc.pending_status());
        }
        dsc
    }
}

impl Target {
    /// The metadata of the version is changed in place; `eval` runs under the object layer's lock.
    pub(crate) async fn write_metadata(&self, eval: EvalMetadataFn) -> S3Result<ObjectInfo> {
        let popts = ObjectOptions {
            m_time: self.opts.m_time,
            version_id: self.opts.version_id.clone(),
            eval_metadata_fn: Some(eval),
            ..Default::default()
        };
        self.cx.objects.put_object_metadata(&self.cx.ctx, &self.bucket, &self.key, popts).await.map_err(|error| self.cx.fail(&error))
    }

    /// The replication of the change and its event.
    pub(crate) async fn settle(&self, name: event::Name, oi: &ObjectInfo) {
        let dsc = self.decide(oi, None).await;
        self.replicate(oi, dsc).await;
        self.announce(name, oi).await;
    }

    pub(crate) async fn read_info(&self) -> S3Result<ObjectInfo> {
        let context = &self.cx;
        context.objects.get_object_info(&context.ctx, &self.bucket, &self.key, self.opts.clone()).await.map_err(|error| context.fail(&error))
    }
}
