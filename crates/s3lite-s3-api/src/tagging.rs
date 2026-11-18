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
    authorize_versioned_request_with_existing_tags, authorize_versioned_request_with_potential_tags, authorize_versioned_request_with_unread_tags,
    current_replication_stats, get_must_replicate_options, get_opts, get_proxy_targets, must_replicate, proxy_tagging_to_rep_target, ProxyRequest,
    PUT_OBJECT_TAGGING_API, REMOVE_OBJECT_TAGGING_API, ReplProxyAPI, schedule_replication, send_event_to, ObjectInfoMustReplicate,
};
use s3lite_services::internal::{event, http as xhttp};
use s3lite_services::internal::bucket::replication;
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags::{self, Tags};
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_types::cmd::{is_err_object_not_found, is_err_version_not_found, object_info_of_err, ObjectInfo};
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP, TAGGING_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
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

pub(crate) async fn put_object_tagging(request: S3Request<PutObjectTaggingInput>) -> S3Result<S3Response<PutObjectTaggingOutput>> {
    let i = &request.input;
    let mut context = Cx::of("PutObjectTagging", &request, &i.bucket, &i.key)?;
    let tags = object_tags(&context, &i.tagging)?;
    // Set so that authorization policies can be applied on the object tags (derived from the body, after the signature check).
    xhttp::hdr::set(&mut Arc::make_mut(&mut context.head).headers, xhttp::AMZ_OBJECT_TAGGING, &tags.string());
    let target = Target::open(context, &i.bucket, &i.key).await?;
    let info = match target.locate(policy::PUT_OBJECT_TAGGING_ACTION, Some(&tags)).await? {
        Found::Here(info) => info,
        Found::Proxied(_) => return Ok(target.proxied_put().await),
    };
    let dsc = target.decide(&info, Some(&tags.string())).await;
    let stored = target.stamped(&dsc);
    let object_info = target.cx.objects.put_object_tags(&target.cx.ctx, ObjectRef::new(&target.bucket, &target.key), &tags.string(), stored).await;
    let object_info = object_info.map_err(|error| target.cx.fail(&error))?;
    target.replicate(&object_info, dsc).await;
    target.announce(event::OBJECT_CREATED_PUT_TAGGING, &object_info).await;
    Ok(S3Response::new(PutObjectTaggingOutput { version_id: named(&object_info.version_id) }))
}

pub(crate) async fn delete_object_tagging(request: S3Request<DeleteObjectTaggingInput>) -> S3Result<S3Response<DeleteObjectTaggingOutput>> {
    let i = &request.input;
    let context = Cx::of("DeleteObjectTagging", &request, &i.bucket, &i.key)?;
    let target = Target::open(context, &i.bucket, &i.key).await?;
    let info = match target.locate(policy::DELETE_OBJECT_TAGGING_ACTION, None).await? {
        Found::Here(info) => info,
        Found::Proxied(info) => return Ok(target.proxied_delete(&info).await),
    };
    let dsc = target.decide(&info, None).await;
    let stored = target.stamped(&dsc);
    let object_info = target.cx.objects.delete_object_tags(&target.cx.ctx, &target.bucket, &target.key, stored).await;
    let object_info = object_info.map_err(|error| target.cx.fail(&error))?;
    target.replicate(&object_info, dsc).await;
    target.announce(event::OBJECT_CREATED_DELETE_TAGGING, &object_info).await;
    Ok(S3Response::new(DeleteObjectTaggingOutput { version_id: named(&object_info.version_id) }))
}

/// The version id a response names (the null version is not announced).
fn named(version: &str) -> Option<String> {
    (!version.is_empty() && version != NULL_VERSION_ID).then(|| version.to_string())
}

/// The tags of the request as our tag type, validated (key and value characters and length, count, unique keys).
pub(crate) fn object_tags(context: &Cx, tagging: &Tagging) -> S3Result<Tags> {
    let mut tags = Tags::default();
    tags.tag_set.is_object = true;
    for tag in &tagging.tag_set {
        let (key, value) = (tag.key.as_deref().unwrap_or(""), tag.value.as_deref().unwrap_or(""));
        tags.tag_set.set(key, value, true).map_err(|error: tags::Error| context.fail(&Error::new(error)))?;
    }
    Ok(tags)
}

impl Target {
    pub(crate) async fn open(context: Cx, bucket: &str, key: &str) -> S3Result<Target> {
        let options = get_opts(&context.state.buckets, &context.ctx, &context.head, bucket, key).await.map_err(|error| context.fail(&error))?;
        Ok(Target { cx: context, bucket: bucket.to_string(), key: key.to_string(), opts: options })
    }

    /// The object version, authorized with the tags it carries. A missing object may be on a replication target.
    async fn locate(&self, action: policy::Action, tags: Option<&Tags>) -> S3Result<Found> {
        let context = &self.cx;
        let read = context.objects.get_object_info(&context.ctx, &self.bucket, &self.key, self.opts.clone()).await;
        let error = match read {
            Ok(info) => return self.authorized(action, info).await,
            Err(error) => error,
        };
        let info = object_info_of_err(&error).unwrap_or_default();
        if (is_err_object_not_found(&error) || is_err_version_not_found(&error)) && self.proxy(action, tags).await? {
            return Ok(Found::Proxied(info));
        }
        Err(self.unreadable(action, &error).await)
    }

    async fn authorized(&self, action: policy::Action, info: ObjectInfo) -> S3Result<Found> {
        let (context, version) = (&self.cx, &self.opts.version_id);
        match authorize_versioned_request_with_existing_tags(&context.auth(), &context.ctx, &context.head, (action, version), &info.user_tags).await {
            ERR_NONE => Ok(Found::Here(info)),
            code => Err(context.deny(code)),
        }
    }

    /// The error answer of a failed read: the authorization first (a missing object is evaluated as untagged, a server error
    /// may still be disclosed to an authorized caller), a local read failure is never turned into a write grant.
    pub(crate) async fn unreadable(&self, action: policy::Action, err: &Error) -> S3Error {
        let (context, version) = (&self.cx, &self.opts.version_id);
        let code = if is_err_object_not_found(err) || is_err_version_not_found(err) {
            authorize_versioned_request_with_existing_tags(&context.auth(), &context.ctx, &context.head, (action, version), "").await
        } else {
            authorize_versioned_request_with_unread_tags(&context.auth(), &context.ctx, &context.head, (action, version), err).await
        };
        if code == ERR_NONE { context.fail(err) } else { context.deny(code) }
    }

    /// Sends the request to the replication targets that have the object. `Ok(false)`: there are none.
    async fn proxy(&self, action: policy::Action, tags: Option<&Tags>) -> S3Result<bool> {
        let context = &self.cx;
        let targets = get_proxy_targets(context.state, &context.ctx, &self.bucket, &self.key, &self.opts).await;
        if targets.empty() {
            return Ok(false);
        }
        let allowed = authorize_versioned_request_with_potential_tags(&context.auth(), &context.ctx, &context.head, (action, &self.opts.version_id)).await;
        if allowed != ERR_NONE {
            return Err(context.deny(allowed));
        }
        let request = ProxyRequest { ctx: &context.ctx, bucket: &self.bucket, object: &self.key, options: &self.opts, targets: &targets };
        let (result, code) = proxy_tagging_to_rep_target(&context.auth(), &request, tags, &context.head, action).await;
        if code != ERR_NONE {
            return Err(context.deny(code));
        }
        let api = if tags.is_some() { PUT_OBJECT_TAGGING_API } else { REMOVE_OBJECT_TAGGING_API };
        self.count_proxy(api, result.err.as_deref())?;
        Ok(true)
    }

    fn count_proxy(&self, api: ReplProxyAPI, failure: Option<&Error>) -> S3Result<()> {
        let stats = current_replication_stats(&self.cx.state.repl);
        stats.inc_proxy(&self.bucket, api, false);
        let Some(failure) = failure else { return Ok(()) };
        stats.inc_proxy(&self.bucket, api, true);
        Err(self.cx.fail(failure))
    }

    /// The replication decision for the new tags of the version that was read.
    pub(crate) async fn decide(&self, info: &ObjectInfo, tags: Option<&str>) -> s3lite_types::reloc::replication::ReplicateDecision {
        let context = &self.cx;
        let mopts = match tags {
            None => info.get_must_replicate_options(replication::METADATA_REPLICATION_TYPE, &self.opts),
            Some(tags) => {
                get_must_replicate_options(&info.user_defined, tags, info.replication_status.clone(), replication::METADATA_REPLICATION_TYPE, &self.opts)
            }
        };
        must_replicate(context.state, &context.ctx, &self.bucket, &self.key, mopts).await
    }

    /// The options of the write: the tagging time and, when the object is replicated, its pending replication status.
    fn stamped(&self, dsc: &s3lite_types::reloc::replication::ReplicateDecision) -> ObjectOptions {
        let mut options = self.opts.clone();
        let (prefix, stamp) = (RESERVED_METADATA_PREFIX_LOWER, utc_now().to_rfc3339_nano());
        let mut stored: HashMap<String, String> = HashMap::new();
        stored.insert(format!("{prefix}{TAGGING_TIMESTAMP}"), stamp.clone());
        if dsc.replicate_any() {
            stored.insert(format!("{prefix}{REPLICATION_TIMESTAMP}"), stamp);
            stored.insert(format!("{prefix}{REPLICATION_STATUS}"), dsc.pending_status());
        }
        options.user_defined = stored;
        options
    }

    pub(crate) async fn replicate(&self, oi: &ObjectInfo, dsc: s3lite_types::reloc::replication::ReplicateDecision) {
        if dsc.replicate_any() {
            schedule_replication(self.cx.state, &self.cx.ctx, oi.clone(), dsc, replication::METADATA_REPLICATION_TYPE).await;
        }
    }

    pub(crate) async fn announce(&self, name: event::Name, oi: &ObjectInfo) {
        let mut sink = Sink::default();
        send_event_to(self.cx.state, access_event(&self.cx, &self.bucket, name, (oi, &mut sink.headers)).await);
    }

    /// 200 with the marker that a replication target did the work; the object version is not known here.
    async fn proxied_put(&self) -> S3Response<PutObjectTaggingOutput> {
        self.announce(event::OBJECT_CREATED_PUT_TAGGING, &ObjectInfo::default()).await;
        proxied(PutObjectTaggingOutput::default())
    }

    async fn proxied_delete(&self, info: &ObjectInfo) -> S3Response<DeleteObjectTaggingOutput> {
        self.announce(event::OBJECT_CREATED_DELETE_TAGGING, info).await;
        proxied(DeleteObjectTaggingOutput::default())
    }
}

/// The response header that tells the request was proxied.
pub(crate) fn proxied<T>(out: T) -> S3Response<T> {
    let mut response = S3Response::new(out);
    put(&mut response.headers, xhttp::SRV_TAGGING_PROXIED, "true");
    response
}
