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
use s3lite_kernel::domain::kernel::amztime::ISO8601Format;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, EvalMetadataFn, ObjectOptions};
use s3lite_services::cmd::{
    enforceRetentionBypassForPut, errorCodeMapExt, isRetentionActionAllowed, monotonicMetadataTimestamp, mustReplicate,
    ObjectInfoMustReplicate,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{auth, event, http as xhttp, logger};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    errorCodes, ErrAccessDenied, ErrInvalidBucketObjectLockConfiguration, ErrMalformedXML, ErrNoSuchObjectLockConfiguration,
};
use s3lite_types::reloc::replication::{ObjectLockRetentionTimestamp, ReplicateDecision, ReplicationStatus, ReplicationTimestamp};
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
use s3s::dto::{
    GetObjectRetentionInput, GetObjectRetentionOutput, ObjectLockRetention, ObjectLockRetentionMode, PutObjectRetentionInput,
    PutObjectRetentionOutput, TimestampFormat,
};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

pub(crate) async fn put_object_retention(req: S3Request<PutObjectRetentionInput>) -> S3Result<S3Response<PutObjectRetentionOutput>> {
    let i = &req.input;
    let cx = Cx::of("PutObjectRetention", &req, &i.bucket, &i.key)?;
    require_checksum(&cx)?;
    let retention = parse(i.retention.as_ref())?;
    let who = caller(&cx);
    if let Some(info) = logger::GetReqInfo(&cx.ctx) {
        info.SetTags("retention", &retention.to_string());
    }
    // The object-lock condition keys come from the body: decided before any bucket or object state is read.
    let action = policy::PutObjectRetentionAction;
    if !isRetentionActionAllowed(&cx.state.iam, action, &i.bucket, &i.key, &retention, &cx.shim, &who.0, who.1).await {
        return Err(cx.deny(ErrAccessDenied));
    }
    require_bucket(&cx, &i.bucket).await?;
    require_lock(&cx, &i.bucket).await?;
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let oi = target.write_metadata(retention_fn(&target, retention, who)).await?;
    target.settle(event::ObjectCreatedPutRetention, &oi).await;
    Ok(S3Response::new(PutObjectRetentionOutput::default()))
}

pub(crate) async fn get_object_retention(req: S3Request<GetObjectRetentionInput>) -> S3Result<S3Response<GetObjectRetentionOutput>> {
    let i = &req.input;
    let cx = Cx::of("GetObjectRetention", &req, &i.bucket, &i.key)?;
    require_lock(&cx, &i.bucket).await?;
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let oi = target.read_info().await?;
    let retention = objectlock::GetObjectRetentionMeta(&oi.UserDefined);
    if !retention.Mode.Valid() {
        return Err(target.cx.deny(ErrNoSuchObjectLockConfiguration));
    }
    target.announce(event::ObjectAccessedGetRetention, &oi).await;
    let shown = ObjectLockRetention {
        mode: Some(ObjectLockRetentionMode::from(retention.Mode.to_string())),
        retain_until_date: retention.RetainUntilDate.Time.map(|t| ts(&t)),
    };
    Ok(S3Response::new(GetObjectRetentionOutput { retention: Some(shown) }))
}

/// The credentials and ownership the request was authenticated with.
fn caller(cx: &Cx) -> (auth::Credentials, bool) {
    logger::GetReqInfo(&cx.ctx).map(|info| (info.Cred.get(), info.Owner.get())).unwrap_or_default()
}

/// The retention of the request through the parser of the stored form: mode and date must come together and the date must
/// lie in the future; an empty retention clears it.
fn parse(retention: Option<&ObjectLockRetention>) -> S3Result<objectlock::ObjectRetention> {
    let xml = retention_xml(retention);
    objectlock::ParseObjectRetention(&mut xml.as_bytes()).map_err(|err| {
        let mut api = errorCodes.ToAPIErr(ErrMalformedXML);
        api.Description = err.to_string();
        from_api(api)
    })
}

fn retention_xml(retention: Option<&ObjectLockRetention>) -> String {
    let Some(r) = retention else { return String::new() };
    let mut xml = String::from("<Retention>");
    if let Some(mode) = &r.mode {
        xml += &format!("<Mode>{}</Mode>", escaped(mode.as_str()));
    }
    if let Some(date) = &r.retain_until_date {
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
pub(crate) async fn require_bucket(cx: &Cx, bucket: &str) -> S3Result<()> {
    cx.objects.GetBucketInfo(&cx.ctx, bucket, BucketOptions::default()).await.map(|_| ()).map_err(|e| cx.fail(&e))
}

/// Object lock must be enabled on the bucket.
pub(crate) async fn require_lock(cx: &Cx, bucket: &str) -> S3Result<()> {
    let locks = cx.state.buckets.bucket_object_lock_sys.Get(bucket).await.unwrap_or_default();
    if locks.LockEnabled { Ok(()) } else { Err(cx.deny(ErrInvalidBucketObjectLockConfiguration)) }
}

/// The metadata callback of a retention change: the stored retention decides whether the new one may replace it, then the
/// mode and date are stored with a monotonic timestamp and the replication decision.
fn retention_fn(target: &Target, retention: objectlock::ObjectRetention, who: (auth::Credentials, bool)) -> EvalMetadataFn {
    let (scope, opts) = (Scope::new(&target.cx, &target.bucket, &target.key), target.opts.clone());
    Arc::new(move |mut oi: ObjectInfo, _gerr: Option<anyhow::Error>| {
        let (scope, opts, retention, who) = (scope.clone(), opts.clone(), retention.clone(), who.clone());
        Box::pin(async move {
            let bypass = enforceRetentionBypassForPut(&scope.state.iam, &scope.ctx, &scope.shim, &oi, &retention, &who.0, who.1);
            if let Err(e) = bypass.await {
                return (oi, ReplicateDecision::default(), Some(e));
            }
            apply_retention(&mut oi, &retention);
            stamp(&mut oi, ObjectLockRetentionTimestamp);
            let dsc = scope.mark_replication(&mut oi, &opts).await;
            (oi, dsc, None)
        })
    })
}

fn apply_retention(oi: &mut ObjectInfo, retention: &objectlock::ObjectRetention) {
    let (mode, until) = (xhttp::AmzObjectLockMode.to_lowercase(), xhttp::AmzObjectLockRetainUntilDate.to_lowercase());
    if retention.Mode.Valid() {
        oi.UserDefined.insert(mode, retention.Mode.to_string());
        oi.UserDefined.insert(until, ISO8601Format(retention.RetainUntilDate.Time.unwrap_or_default()));
    } else {
        oi.UserDefined.insert(mode, String::new());
        oi.UserDefined.insert(until, String::new());
    }
}

/// The time of this lock change, never earlier than the one stored (replicas order changes by it).
pub(crate) fn stamp(oi: &mut ObjectInfo, name: &str) {
    let key = format!("{ReservedMetadataPrefixLower}{name}");
    let previous = oi.UserDefined.get(&key).cloned().unwrap_or_default();
    oi.UserDefined.insert(key, monotonicMetadataTimestamp(&UTCNow().to_rfc3339_nano(), &previous));
}

impl Scope {
    /// The replication decision for a metadata change; a selected object gets its pending replication status.
    pub(crate) async fn mark_replication(&self, oi: &mut ObjectInfo, opts: &ObjectOptions) -> ReplicateDecision {
        let mopts = oi.getMustReplicateOptions(replication::MetadataReplicationType, opts);
        let dsc = mustReplicate(self.state, &self.ctx, &self.bucket, &self.key, mopts).await;
        if dsc.ReplicateAny() {
            let prefix = ReservedMetadataPrefixLower;
            oi.UserDefined.insert(format!("{prefix}{ReplicationTimestamp}"), UTCNow().to_rfc3339_nano());
            oi.UserDefined.insert(format!("{prefix}{ReplicationStatus}"), dsc.PendingStatus());
        }
        dsc
    }
}

impl Target {
    /// The metadata of the version is changed in place; `eval` runs under the object layer's lock.
    pub(crate) async fn write_metadata(&self, eval: EvalMetadataFn) -> S3Result<ObjectInfo> {
        let popts = ObjectOptions {
            MTime: self.opts.MTime,
            VersionID: self.opts.VersionID.clone(),
            EvalMetadataFn: Some(eval),
            ..Default::default()
        };
        self.cx.objects.PutObjectMetadata(&self.cx.ctx, &self.bucket, &self.key, popts).await.map_err(|e| self.cx.fail(&e))
    }

    /// The replication of the change and its event.
    pub(crate) async fn settle(&self, name: event::Name, oi: &ObjectInfo) {
        let dsc = self.decide(oi, None).await;
        self.replicate(oi, dsc).await;
        self.announce(name, oi).await;
    }

    pub(crate) async fn read_info(&self) -> S3Result<ObjectInfo> {
        let cx = &self.cx;
        cx.objects.GetObjectInfo(&cx.ctx, &self.bucket, &self.key, self.opts.clone()).await.map_err(|e| cx.fail(&e))
    }
}
