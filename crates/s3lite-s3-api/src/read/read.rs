use s3lite_http::internal::http as xhttp;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::cmd::{
    AuthCtx, EventArgs, HeaderEnv, IlmSlots, LcEventSrc, ObjectInfoMetaCrypt,
    apply_expiry_rule, authorize_bucket_request_with,
    authorize_request_with, authorize_versioned_request_with_existing_tags,
    authorize_versioned_request_with_potential_tags, authorize_versioned_request_with_unread_tags,
    can_return_object_tags_header, eval_action_from_lifecycle,
    get_condition_values, get_opts, get_replication_config, queue_replication_heal, recheck_read_expiry, set_object_headers, set_parts_count_headers, to_api_error,
};
use crate::ctx::Cx;
use anyhow::Error;
use http::{HeaderMap, HeaderValue};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::{auth, crypto, event, hash};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{HTTPRangeSpec, InvalidRange, ObjectInfo, parse_request_range_spec};
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_BAD_REQUEST, ERR_INVALID_RANGE, ERR_INVALID_RANGE_PART_NUMBER, ERR_NONE,
    ERR_NO_SUCH_KEY,
};
use s3s::{S3Error, S3Request, S3Result};
use crate::read::trust_headers::{access_event, marker_headers, response_overrides, trust_replication_of};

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
    pub(crate) async fn begin<T>(request: &S3Request<T>, bucket: &str, key: &str) -> S3Result<Read> {
        let mut reader = Read::open(request, (bucket, key)).await?;
        reader.trust_replication().await?;
        reader.rs = reader.range()?;
        Ok(reader)
    }

    /// The first steps of `begin`: the SSE-S3/KMS refusal, the options and authorization before the tags are read.
    pub(crate) async fn open<T>(request: &S3Request<T>, target: (&str, &str)) -> S3Result<Read> {
        let (bucket, key) = target;
        let context = Cx::of(request);
        if crypto::S3.is_requested(&context.head.headers) || crypto::S3KMS.is_requested(&context.head.headers) {
            return Err(context.deny(ERR_BAD_REQUEST));
        }
        let options = get_opts(&context.state.buckets, &context.ctx, &context.head, bucket, key).await.map_err(|error| context.fail(&error))?;
        let (bucket, key) = (bucket.to_string(), key.to_string());
        let reader = Read { cx: context, bucket, key, opts: options, rs: None, anonymous: request.credentials.is_none() };
        reader.authenticate().await?;
        Ok(reader)
    }

pub(crate) fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.cx.state)
    }

    async fn authenticate(&self) -> S3Result<()> {
        let context = &self.cx;
        let code = authorize_versioned_request_with_potential_tags(
            &context.auth(), &context.ctx, &context.head, (policy::GET_OBJECT_ACTION, &self.opts.version_id),
        ).await;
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

/// The `Range` header: refused together with a part number; s3s has refused a malformed one already, and a range that cannot be
    /// satisfied (a suffix of no bytes) is InvalidRange.
    fn range(&self) -> S3Result<Option<HTTPRangeSpec>> {
        let header = self.cx.head.value(xhttp::RANGE);
        if header.is_empty() {
            return Ok(None);
        }
        if self.opts.part_number > 0 {
            return Err(self.cx.deny(ERR_INVALID_RANGE_PART_NUMBER));
        }
        parse_request_range_spec(&header).map(Some).map_err(|_| self.cx.deny(ERR_INVALID_RANGE))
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

    /// A replica's HEAD response has no error document. Translate the status text
    /// synthesized by the S3 client into the S3 error code for an invalid range.
    pub(crate) fn proxy_error(&self, error: &Error) -> S3Error {
        let response = s3lite_errkit::find::<_, s3lite_services::s3_client::ErrorResponse>(error);
        if response.is_some_and(|response| response.status_code == 416 && response.code == "416 Range Not Satisfiable") {
            return self.cx.fail(&InvalidRange::default().into());
        }
        self.cx.fail(error)
    }

/// Applies the expiry rule of the bucket lifecycle to an object that is read: an expired object is removed and
    /// answers NoSuchKey, unless the rule only drops the restored copy of a tiered object.
    pub(crate) async fn expire_on_read(&self, oi: &ObjectInfo, source: LcEventSrc) -> S3Result<()> {
        let context = &self.cx;
        let state = context.state;
        let Ok(lc) = state.ilm.lifecycle_sys().get_value(&self.bucket).await else { return Ok(()) };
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
            let checksums = oi.decrypt_checksums(context.state.host_ports(), self.opts.part_number, &context.head.headers).await.0.unwrap_or_default();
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
