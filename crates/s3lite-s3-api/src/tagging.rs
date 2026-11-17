//! PutObjectTagging and DeleteObjectTagging, step by step like the old handlers. The tags of the request arrive as typed
//! DTOs and become our tag type directly (validated like the parsed XML was). Authorization depends on the tags the stored
//! object carries, so it happens after the object is read; an object that is not here may live on a replication target,
//! which then gets the request (proxy).
use crate::ctx::Cx;
use crate::read::{access_event, put};
use crate::reply::Sink;
use anyhow::Error;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_services::cmd::{
    authorizeVersionedRequestWithExistingTags, authorizeVersionedRequestWithPotentialTags, authorizeVersionedRequestWithUnreadTags,
    currentReplicationStats, getMustReplicateOptions, getOpts, getProxyTargets, mustReplicate, proxyTaggingToRepTarget,
    putObjectTaggingAPI, removeObjectTaggingAPI, replProxyAPI, scheduleReplication, sendEventTo, ObjectInfoMustReplicate,
};
use s3lite_services::internal::{event, http as xhttp};
use s3lite_services::internal::bucket::replication;
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags::{self, Tags};
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_types::cmd::{isErrObjectNotFound, isErrVersionNotFound, objectInfoOfErr, ObjectInfo};
use s3lite_types::reloc::api_errors::ErrNone;
use s3lite_types::reloc::replication::{ReplicationStatus, ReplicationTimestamp, TaggingTimestamp};
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3s::dto::{DeleteObjectTaggingInput, DeleteObjectTaggingOutput, PutObjectTaggingInput, PutObjectTaggingOutput, Tagging};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::Arc;

/// The request of a tagging write: its context, the target and the options of the object version.
pub(crate) struct Target {
    pub cx: Cx,
    pub bucket: String,
    pub key: String,
    pub opts: ObjectOptions,
}

/// Where the object was found.
enum Found {
    Here(ObjectInfo),
    /// The request was answered by a replication target (the object of the event, when the read said which it was).
    Proxied(ObjectInfo),
}

pub(crate) async fn put_object_tagging(req: S3Request<PutObjectTaggingInput>) -> S3Result<S3Response<PutObjectTaggingOutput>> {
    let i = &req.input;
    let mut cx = Cx::of("PutObjectTagging", &req, &i.bucket, &i.key)?;
    let tags = object_tags(&cx, &i.tagging)?;
    // Set so that authorization policies can be applied on the object tags (derived from the body, after the signature check).
    xhttp::hdr::set(&mut Arc::make_mut(&mut cx.head).headers, xhttp::AmzObjectTagging, &tags.String());
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let info = match target.locate(policy::PutObjectTaggingAction, Some(&tags)).await? {
        Found::Here(info) => info,
        Found::Proxied(_) => return Ok(target.proxied_put().await),
    };
    let dsc = target.decide(&info, Some(&tags.String())).await;
    let stored = target.stamped(&dsc);
    let oi = target.cx.objects.PutObjectTags(&target.cx.ctx, ObjectRef::new(&target.bucket, &target.key), &tags.String(), stored).await;
    let oi = oi.map_err(|e| target.cx.fail(&e))?;
    target.replicate(&oi, dsc).await;
    target.announce(event::ObjectCreatedPutTagging, &oi).await;
    Ok(S3Response::new(PutObjectTaggingOutput { version_id: named(&oi.VersionID) }))
}

pub(crate) async fn delete_object_tagging(req: S3Request<DeleteObjectTaggingInput>) -> S3Result<S3Response<DeleteObjectTaggingOutput>> {
    let i = &req.input;
    let cx = Cx::of("DeleteObjectTagging", &req, &i.bucket, &i.key)?;
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let info = match target.locate(policy::DeleteObjectTaggingAction, None).await? {
        Found::Here(info) => info,
        Found::Proxied(info) => return Ok(target.proxied_delete(&info).await),
    };
    let dsc = target.decide(&info, None).await;
    let stored = target.stamped(&dsc);
    let oi = target.cx.objects.DeleteObjectTags(&target.cx.ctx, &target.bucket, &target.key, stored).await;
    let oi = oi.map_err(|e| target.cx.fail(&e))?;
    target.replicate(&oi, dsc).await;
    target.announce(event::ObjectCreatedDeleteTagging, &oi).await;
    Ok(S3Response::new(DeleteObjectTaggingOutput { version_id: named(&oi.VersionID) }))
}

/// The version id a response names (the null version is not announced).
fn named(version: &str) -> Option<String> {
    (!version.is_empty() && version != nullVersionID).then(|| version.to_string())
}

/// The tags of the request as our tag type, validated (key and value characters and length, count, unique keys).
pub(crate) fn object_tags(cx: &Cx, tagging: &Tagging) -> S3Result<Tags> {
    let mut tags = Tags::default();
    tags.TagSet.isObject = true;
    for tag in &tagging.tag_set {
        let (key, value) = (tag.key.as_deref().unwrap_or(""), tag.value.as_deref().unwrap_or(""));
        tags.TagSet.set(key, value, true).map_err(|e: tags::Error| cx.fail(&Error::new(e)))?;
    }
    Ok(tags)
}

impl Target {
    pub(crate) async fn open(cx: Cx, bucket: &str, key: &str) -> S3Result<Target> {
        let opts = getOpts(&cx.state.buckets, &cx.ctx, &cx.head, bucket, key).await.map_err(|e| cx.fail(&e))?;
        Ok(Target { cx, bucket: bucket.to_string(), key: key.to_string(), opts })
    }

    /// The object version, authorized with the tags it carries. A missing object may be on a replication target.
    async fn locate(&self, action: policy::Action, tags: Option<&Tags>) -> S3Result<Found> {
        let cx = &self.cx;
        let read = cx.objects.GetObjectInfo(&cx.ctx, &self.bucket, &self.key, self.opts.clone()).await;
        let err = match read {
            Ok(info) => return self.authorized(action, info).await,
            Err(err) => err,
        };
        let info = objectInfoOfErr(&err).unwrap_or_default();
        if (isErrObjectNotFound(&err) || isErrVersionNotFound(&err)) && self.proxy(action, tags).await? {
            return Ok(Found::Proxied(info));
        }
        Err(self.unreadable(action, &err).await)
    }

    async fn authorized(&self, action: policy::Action, info: ObjectInfo) -> S3Result<Found> {
        let (cx, version) = (&self.cx, &self.opts.VersionID);
        match authorizeVersionedRequestWithExistingTags(&cx.auth(), &cx.ctx, &cx.head, (action, version), &info.UserTags).await {
            ErrNone => Ok(Found::Here(info)),
            code => Err(cx.deny(code)),
        }
    }

    /// The error answer of a failed read: the authorization first (a missing object is evaluated as untagged, a server error
    /// may still be disclosed to an authorized caller), a local read failure is never turned into a write grant.
    pub(crate) async fn unreadable(&self, action: policy::Action, err: &Error) -> S3Error {
        let (cx, version) = (&self.cx, &self.opts.VersionID);
        let code = if isErrObjectNotFound(err) || isErrVersionNotFound(err) {
            authorizeVersionedRequestWithExistingTags(&cx.auth(), &cx.ctx, &cx.head, (action, version), "").await
        } else {
            authorizeVersionedRequestWithUnreadTags(&cx.auth(), &cx.ctx, &cx.head, (action, version), err).await
        };
        if code == ErrNone { cx.fail(err) } else { cx.deny(code) }
    }

    /// Sends the request to the replication targets that have the object. `Ok(false)`: there are none.
    async fn proxy(&self, action: policy::Action, tags: Option<&Tags>) -> S3Result<bool> {
        let cx = &self.cx;
        let targets = getProxyTargets(cx.state, &cx.ctx, &self.bucket, &self.key, &self.opts).await;
        if targets.Empty() {
            return Ok(false);
        }
        let allowed = authorizeVersionedRequestWithPotentialTags(&cx.auth(), &cx.ctx, &cx.head, (action, &self.opts.VersionID)).await;
        if allowed != ErrNone {
            return Err(cx.deny(allowed));
        }
        let (result, code) = proxyTaggingToRepTarget(&cx.auth(), &cx.ctx, &self.bucket, &self.key, tags, &self.opts, &targets, &cx.head, action).await;
        if code != ErrNone {
            return Err(cx.deny(code));
        }
        let api = if tags.is_some() { putObjectTaggingAPI } else { removeObjectTaggingAPI };
        self.count_proxy(api, result.Err.as_deref())?;
        Ok(true)
    }

    fn count_proxy(&self, api: replProxyAPI, failure: Option<&Error>) -> S3Result<()> {
        let stats = currentReplicationStats(&self.cx.state.repl);
        stats.incProxy(&self.bucket, api, false);
        let Some(failure) = failure else { return Ok(()) };
        stats.incProxy(&self.bucket, api, true);
        Err(self.cx.fail(failure))
    }

    /// The replication decision for the new tags of the version that was read.
    pub(crate) async fn decide(&self, info: &ObjectInfo, tags: Option<&str>) -> s3lite_types::reloc::replication::ReplicateDecision {
        let cx = &self.cx;
        let mopts = match tags {
            None => info.getMustReplicateOptions(replication::MetadataReplicationType, &self.opts),
            Some(tags) => {
                getMustReplicateOptions(&info.UserDefined, tags, info.ReplicationStatus.clone(), replication::MetadataReplicationType, &self.opts)
            }
        };
        mustReplicate(cx.state, &cx.ctx, &self.bucket, &self.key, mopts).await
    }

    /// The options of the write: the tagging time and, when the object is replicated, its pending replication status.
    fn stamped(&self, dsc: &s3lite_types::reloc::replication::ReplicateDecision) -> ObjectOptions {
        let mut opts = self.opts.clone();
        let (prefix, stamp) = (ReservedMetadataPrefixLower, UTCNow().to_rfc3339_nano());
        let mut stored: HashMap<String, String> = HashMap::new();
        stored.insert(format!("{prefix}{TaggingTimestamp}"), stamp.clone());
        if dsc.ReplicateAny() {
            stored.insert(format!("{prefix}{ReplicationTimestamp}"), stamp);
            stored.insert(format!("{prefix}{ReplicationStatus}"), dsc.PendingStatus());
        }
        opts.UserDefined = stored;
        opts
    }

    pub(crate) async fn replicate(&self, oi: &ObjectInfo, dsc: s3lite_types::reloc::replication::ReplicateDecision) {
        if dsc.ReplicateAny() {
            scheduleReplication(self.cx.state, &self.cx.ctx, oi.clone(), dsc, replication::MetadataReplicationType).await;
        }
    }

    pub(crate) async fn announce(&self, name: event::Name, oi: &ObjectInfo) {
        let mut sink = Sink::default();
        sendEventTo(self.cx.state, access_event(&self.cx, &self.bucket, name, (oi, &mut sink.headers)).await);
    }

    /// 200 with the marker that a replication target did the work; the object version is not known here.
    async fn proxied_put(&self) -> S3Response<PutObjectTaggingOutput> {
        self.announce(event::ObjectCreatedPutTagging, &ObjectInfo::default()).await;
        proxied(PutObjectTaggingOutput::default())
    }

    async fn proxied_delete(&self, info: &ObjectInfo) -> S3Response<DeleteObjectTaggingOutput> {
        self.announce(event::ObjectCreatedDeleteTagging, info).await;
        proxied(DeleteObjectTaggingOutput::default())
    }
}

/// The response header that tells the request was proxied.
pub(crate) fn proxied<T>(out: T) -> S3Response<T> {
    let mut resp = S3Response::new(out);
    put(&mut resp.headers, xhttp::SrvTaggingProxied, "true");
    resp
}
