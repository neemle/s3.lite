//! What GetObject and HeadObject share: the request context, the authorization with the stored tags of the object, the
//! replication trust, the range, the expiry rule applied on read, the object lock filter and the response headers.
//! The old handlers `getObjectHandler` and `headObjectHandler` did these steps inline; here each is a function.
use crate::ctx::{event_params, Cx};
use anyhow::Error;
use http::{HeaderMap, HeaderName, HeaderValue};
use std::sync::Arc;
use s3lite_http::internal::http as xhttp;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{ ObjRef,
    apply_expiry_rule, apply_replication_trust, authorize_bucket_request_with, authorize_request_with, EventArgs,
    extract_resp_elements,
    authorize_versioned_request_with_existing_tags, authorize_versioned_request_with_potential_tags,
    authorize_versioned_request_with_unread_tags, can_return_object_tags_header,
    eval_action_from_lifecycle, get_condition_values, get_opts, get_replication_config, has_replication_marker,
    has_replication_marker_header, LcEventSrc, HeaderEnv, recheck_read_expiry, replication_permission_allowed, set_object_headers,
    set_parts_count_headers, to_api_error, AuthCtx, ObjectInfoMetaCrypt, queue_replication_heal,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::{auth, crypto, event, handlers, hash, logger};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{parse_request_range_spec, HTTPRangeSpec, ObjectInfo};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_types::reloc::api_errors::{ERR_BAD_REQUEST, ERR_INVALID_RANGE, ERR_INVALID_RANGE_PART_NUMBER, ERR_NO_SUCH_KEY, ERR_NONE};
use s3s::{S3Error, S3Request, S3Result};

/// The response parameters of a presigned GET/HEAD that override stored headers (`response-content-type`, ...).
const RESPONSE_OVERRIDES: [(&str, &str); 6] = [
    ("response-expires", "Expires"),
    ("response-content-type", "Content-Type"),
    ("response-cache-control", "Cache-Control"),
    ("response-content-encoding", "Content-Encoding"),
    ("response-content-language", "Content-Language"),
    ("response-content-disposition", "Content-Disposition"),
];

/// One read request after the checks both operations make first: the context of the call, the target, the object-layer
/// options and the range.
pub(crate) struct Read {
    pub cx: Cx,
    pub bucket: String,
    pub key: String,
    pub opts: ObjectOptions,
    pub rs: Option<HTTPRangeSpec>,
    pub anonymous: bool,
}

impl Read {
    /// The steps of the old handlers up to the object-layer call: SSE-S3/KMS request headers are refused, the options
    /// are built, the caller is authorized for the action, replication trust is applied, the range is parsed.
    pub(crate) async fn begin<T>(api: &str, request: &S3Request<T>, bucket: &str, key: &str) -> S3Result<Read> {
        let mut reader = Read::open(api, request, (bucket, key), false).await?;
        reader.trust_replication().await?;
        reader.rs = reader.range()?;
        Ok(reader)
    }

    /// The first steps of `begin`: the SSE-S3/KMS refusal, the options and the authorization (with `potential` also for
    /// every tag set the policies could depend on, as SelectObjectContent does before it has read the object).
    pub(crate) async fn open<T>(api: &str, request: &S3Request<T>, target: (&str, &str), potential: bool) -> S3Result<Read> {
        let (bucket, key) = target;
        let context = Cx::of(api, request, bucket, key)?;
        if crypto::S3.is_requested(&context.head.headers) || crypto::S3KMS.is_requested(&context.head.headers) {
            return Err(context.deny(ERR_BAD_REQUEST));
        }
        let options = get_opts(&context.state.buckets, &context.ctx, &context.head, bucket, key).await.map_err(|error| context.fail(&error))?;
        let (bucket, key) = (bucket.to_string(), key.to_string());
        let reader = Read { cx: context, bucket, key, opts: options, rs: None, anonymous: request.credentials.is_none() };
        reader.authenticate(potential).await?;
        Ok(reader)
    }

    pub(crate) fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.cx.state)
    }

    async fn authenticate(&self, potential: bool) -> S3Result<()> {
        let context = &self.cx;
        let mut code = authorize_request_with(&self.auth(), &context.ctx, &context.head, policy::GET_OBJECT_ACTION).await;
        if code == ERR_NONE && potential {
            code = authorize_versioned_request_with_potential_tags(&context.auth(), &context.ctx, &context.head, (policy::GET_OBJECT_ACTION, &self.opts.version_id)).await;
        }
        if code == ERR_NONE {
            return Ok(());
        }
        Err(self.cx.deny(self.refined(code).await))
    }

    /// An anonymous caller that may list the bucket learns that the key does not exist (404) instead of AccessDenied.
    pub(crate) async fn refined(&self, code: APIErrorCode) -> APIErrorCode {
        if !self.anonymous_may_list().await {
            return code;
        }
        match self.cx.objects.get_object_info(&self.cx.ctx, &self.bucket, &self.key, self.opts.clone()).await {
            Err(error) if to_api_error(&self.cx.ctx, &error).code == "NoSuchKey" => ERR_NO_SUCH_KEY,
            _ => code,
        }
    }

    /// True for an anonymous caller that the bucket policy allows to list the bucket.
    pub(crate) async fn anonymous_may_list(&self) -> bool {
        if !self.anonymous {
            return false;
        }
        let listing = policy::BucketPolicyArgs {
            action: policy::LIST_BUCKET_ACTION,
            bucket_name: self.bucket.clone(),
            condition_values: get_condition_values(&self.cx.state.iam, &self.cx.head, "", &auth::anonymous_credentials()),
            is_owner: false,
            ..Default::default()
        };
        self.cx.state.buckets.policy_sys.is_allowed(listing).await
    }

    async fn trust_replication(&mut self) -> S3Result<()> {
        if !trust_replication_of(&mut self.cx, &self.bucket, &self.key).await {
            return Ok(());
        }
        let context = &self.cx;
        self.opts = get_opts(&context.state.buckets, &context.ctx, &context.head, &self.bucket, &self.key).await.map_err(|error| context.fail(&error))?;
        Ok(())
    }

    /// The `Range` header: refused together with a part number, a malformed one is ignored like S3 does, a range with the
    /// first byte after the last one is InvalidRange.
    fn range(&self) -> S3Result<Option<HTTPRangeSpec>> {
        let header = self.cx.head.value(xhttp::RANGE);
        if header.is_empty() {
            return Ok(None);
        }
        if self.opts.part_number > 0 {
            return Err(self.cx.deny(ERR_INVALID_RANGE_PART_NUMBER));
        }
        match parse_request_range_spec(&header) {
            Ok(rs) => Ok(Some(rs)),
            Err(error) if s3lite_errkit::has(&error, &RequestError::InvalidRange) => Err(self.cx.deny(ERR_INVALID_RANGE)),
            Err(_) => Ok(None),
        }
    }

    /// Authorizes the read against the tags the stored object carries.
    pub(crate) async fn authorize_existing(&self, tags: &str) -> S3Result<()> {
        let version = &self.opts.version_id;
        let auth = self.auth();
        let code = authorize_versioned_request_with_existing_tags(&auth, &self.cx.ctx, &self.cx.head, (policy::GET_OBJECT_ACTION, version), tags);
        match code.await {
            ERR_NONE => Ok(()),
            code => Err(self.cx.deny(code)),
        }
    }

    /// Authorizes after a failed read: with the stored tags when the object was read far enough to know them, else with
    /// every tag set the policies could depend on (an anonymous caller that may list the bucket sees NoSuchKey).
    pub(crate) async fn authorize_failed(&self, stored: Option<&str>, read_err: &Error) -> S3Result<()> {
        if let Some(tags) = stored {
            return self.authorize_existing(tags).await;
        }
        let context = &self.cx;
        let missing = to_api_error(&context.ctx, read_err).code == "NoSuchKey";
        if self.anonymous && missing && authorize_bucket_request_with(&self.auth(), &context.ctx, &context.head, policy::LIST_BUCKET_ACTION).await == ERR_NONE {
            return Ok(());
        }
        match authorize_versioned_request_with_unread_tags(&self.auth(), &context.ctx, &context.head, (policy::GET_OBJECT_ACTION, &self.opts.version_id), read_err).await {
            ERR_NONE => Ok(()),
            code => Err(context.deny(code)),
        }
    }

    /// Applies the expiry rule of the bucket lifecycle to an object that is read: an expired object is removed and
    /// answers NoSuchKey, unless the rule only drops the restored copy of a tiered object.
    pub(crate) async fn expire_on_read(&self, oi: &ObjectInfo, source: LcEventSrc) -> S3Result<()> {
        let context = &self.cx;
        let state = context.state;
        let Ok(lc) = state.ilm.lifecycle_sys.get_value(&self.bucket).await else { return Ok(()) };
        let locks = state.buckets.bucket_object_lock_sys.get_value(&self.bucket).await.map_err(|error| context.fail(&error))?;
        let replication = get_replication_config(&state.buckets, &context.ctx, &self.bucket).await.map_err(|error| context.fail(&error))?;
        let event = eval_action_from_lifecycle(&context.ctx, lc, locks, replication.as_ref(), oi.clone()).await;
        let (info, event) = recheck_read_expiry(state, &context.ctx, &context.objects, oi.clone(), event).await;
        if !event.action.delete() {
            return Ok(());
        }
        apply_expiry_rule(&state.ilm, event.clone(), source, info);
        if event.action.delete_restored() {
            return Ok(());
        }
        Err(context.deny(ERR_NO_SUCH_KEY))
    }

    /// Queues the object for replication healing (the old handlers do it for every local read).
    pub(crate) async fn queue_heal(&self, oi: &ObjectInfo) {
        queue_replication_heal(self.cx.state, &self.cx.ctx, &self.bucket, oi.clone(), 0).await;
    }

    /// Drops the retention and legal-hold metadata the caller may not read.
    pub(crate) async fn filter_lock(&self, oi: &mut ObjectInfo) {
        let context = &self.cx;
        let retention = authorize_request_with(&self.auth(), &context.ctx, &context.head, policy::GET_OBJECT_RETENTION_ACTION).await;
        let hold = authorize_request_with(&self.auth(), &context.ctx, &context.head, policy::GET_OBJECT_LEGAL_HOLD_ACTION).await;
        oi.user_defined = objectlock::filter_object_lock_metadata(&oi.user_defined, retention != ERR_NONE, hold != ERR_NONE);
    }

    /// The header block of a successful read: checksums when asked for, tag count, the standard object headers, the
    /// parts count of a part request and the `response-*` overrides.
    pub(crate) async fn object_headers(&mut self, w: &mut HeaderMap, oi: &ObjectInfo) -> S3Result<()> {
        let context = &self.cx;
        if context.head.value(xhttp::AMZ_CHECKSUM_MODE) == "ENABLED" && self.rs.is_none() {
            // S3 silently drops checksums on range requests.
            let checksums = oi.decrypt_checksums(&context.state.cfg, self.opts.part_number, &context.head.headers).await.0.unwrap_or_default();
            { let headers = &mut *w; hash::add_checksum_header(headers, &checksums); }
        }
        let tagged = !oi.user_tags.is_empty();
        self.opts.tagging_count = tagged && can_return_object_tags_header(&context.auth(), &context.ctx, &context.head, &self.opts.version_id, &oi.user_tags).await;
        set_object_headers(&HeaderEnv { app: context.state, ctx: &context.ctx }, w, oi.clone(), self.rs.clone(), self.opts.clone()).await.map_err(|error| context.fail(&error))?;
        if self.opts.part_number > 0 && !oi.parts.is_empty() {
            set_parts_count_headers(w, oi);
        }
        response_overrides(w, &context.head.form());
        Ok(())
    }

    /// The notification event of a successful read.
    pub(crate) async fn event_args(&self, name: event::Name, oi: &ObjectInfo, w: &mut HeaderMap) -> EventArgs {
        access_event(&self.cx, &self.bucket, name, (oi, w)).await
    }

    /// An object-layer error answered with the replication headers of a delete marker (`extra` carries more headers).
    pub(crate) async fn marker_error(&self, err: &Error, info: Option<&ObjectInfo>, extra: HeaderMap, exclusive: bool) -> S3Error {
        let mut headers = extra;
        headers.insert(http::header::CONTENT_TYPE, HeaderValue::from_static("application/xml"));
        if let Some(oi) = info {
            marker_headers(&mut headers, oi, exclusive);
            self.queue_heal(oi).await;
        }
        let mut error = self.cx.fail(err);
        error.set_headers(headers);
        error
    }
}

/// A request that carries replication markers is trusted when the caller may replicate the object: the context and the
/// request then carry the trust. True when the request is trusted.
pub(crate) async fn trust_replication_of(context: &mut Cx, bucket: &str, key: &str) -> bool {
    if !has_replication_marker_header(&context.head.headers) {
        return false;
    }
    let marked = has_replication_marker(&context.head.headers);
    let trusted = marked && replication_permission_allowed(&context.auth(), &context.ctx, &context.head, ObjRef { bucket, object: key }, policy::REPLICATE_OBJECT_ACTION).await;
    let (ctx, head) = apply_replication_trust(&context.ctx, &context.head, trusted, trusted);
    context.ctx = ctx;
    context.head = Arc::new(head);
    trusted
}

/// The notification event of an object access; the request ids of the reply are put into the response headers first.
pub(crate) async fn access_event(context: &Cx, bucket: &str, name: event::Name, reply: (&ObjectInfo, &mut HeaderMap)) -> EventArgs {
    let (oi, w) = reply;
    if let Some(info) = logger::get_req_info(&context.ctx) {
        xhttp::hdr::set(w, xhttp::AMZ_REQUEST_ID, &info.request_id);
    }
    xhttp::hdr::set(w, xhttp::AMZ_REQUEST_HOST_ID, context.state.rt.local_node_name_hex.read().clone());
    EventArgs {
        event_name: name,
        bucket_name: bucket.to_string(),
        object: oi.clone(),
        req_params: event_params(context.state, &context.ctx, &context.head),
        resp_elements: extract_resp_elements(w),
        user_agent: context.head.value("User-Agent"),
        host: handlers::get_source_ip(&context.head.source()),
    }
}

/// `setHeadGetRespHeaders`: the `response-*` query parameters replace the stored headers.
fn response_overrides(w: &mut HeaderMap, form: &s3lite_urlkit::Values) {
    for (parameter, header) in RESPONSE_OVERRIDES {
        let values = form.iter().find(|(k, _)| k.eq_ignore_ascii_case(parameter)).map(|(_, value)| value.join(","));
        if let Some(value) = values {
            xhttp::hdr::set(w, header, value);
        }
    }
}

/// The replication state of a delete marker or a purged version, and the marker flags S3 shows for a deleted version.
/// With `exclusive` the purge status wins over the marker status (HeadObject), else both are shown (GetObject).
fn marker_headers(headers: &mut HeaderMap, oi: &ObjectInfo, exclusive: bool) {
    let purge = !oi.version_purge_status.empty();
    if purge {
        put(headers, xhttp::SRV_DELETE_REPLICATION_STATUS, &oi.version_purge_status.to_string());
    }
    if !oi.replication_status.empty() && oi.delete_marker && !(exclusive && purge) {
        put(headers, xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS, &oi.replication_status.to_string());
    }
    if !oi.version_id.is_empty() && oi.delete_marker {
        put(headers, xhttp::AMZ_VERSION_ID, &oi.version_id);
        put(headers, xhttp::AMZ_DELETE_MARKER, &oi.delete_marker.to_string());
    }
}

pub(crate) fn put(headers: &mut HeaderMap, name: &str, value: &str) {
    let name = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes());
    if let (Ok(name), Ok(value)) = (name, HeaderValue::from_str(value)) {
        headers.insert(name, value);
    }
}

/// The SSE response headers of an encrypted object (the SSE-C ones repeat the algorithm and key digest of the request).
pub(crate) fn sse_headers(w: &mut HeaderMap, headers: &HeaderMap, oi: &ObjectInfo) {
    let metadata = &oi.user_defined;
    if crypto::S3KMS.is_encrypted(metadata) {
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS);
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, oi.kms_key_id());
        if let Some(context) = metadata.get(crypto::META_CONTEXT) {
            xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, context);
        }
    } else if crypto::S3.is_encrypted(metadata) {
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES);
    } else if crypto::SSEC.is_encrypted(metadata) {
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM));
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5));
    }
}
