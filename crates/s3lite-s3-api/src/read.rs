//! What GetObject and HeadObject share: the request context, the authorization with the stored tags of the object, the
//! replication trust, the range, the expiry rule applied on read, the object lock filter and the response headers.
//! The old handlers `getObjectHandler` and `headObjectHandler` did these steps inline; here each is a function.
use crate::ctx::{event_params, Cx};
use anyhow::Error;
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_http::internal::http as xhttp;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{ ObjRef,
    applyExpiryRule, applyReplicationTrust, authorizeBucketRequestWith, authorizeRequestWith, eventArgs,
    extractRespElements,
    authorizeVersionedRequestWithExistingTags, authorizeVersionedRequestWithPotentialTags,
    authorizeVersionedRequestWithUnreadTags, canReturnObjectTagsHeader,
    evalActionFromLifecycle, getConditionValues, getOpts, getReplicationConfig, hasReplicationMarker,
    hasReplicationMarkerHeader, lcEventSrc, HeaderEnv, recheckReadExpiry, replicationPermissionAllowed, setObjectHeaders,
    setPartsCountHeaders, toAPIError, AuthCtx, ObjectInfoMetaCrypt, QueueReplicationHeal,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::{auth, crypto, event, handlers, hash, logger};
use s3lite_services::pkg::policy;
use s3lite_services::vendor::net_http as nh;
use s3lite_services::vendor::net_http::ResponseWriter;
use s3lite_types::cmd::{parseRequestRangeSpec, HTTPRangeSpec, ObjectInfo};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_types::reloc::api_errors::{ErrBadRequest, ErrInvalidRange, ErrInvalidRangePartNumber, ErrNoSuchKey, ErrNone};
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
    pub(crate) async fn begin<T>(api: &str, req: &S3Request<T>, bucket: &str, key: &str) -> S3Result<Read> {
        let mut rd = Read::open(api, req, (bucket, key), false).await?;
        rd.trust_replication().await?;
        rd.rs = rd.range()?;
        Ok(rd)
    }

    /// The first steps of `begin`: the SSE-S3/KMS refusal, the options and the authorization (with `potential` also for
    /// every tag set the policies could depend on, as SelectObjectContent does before it has read the object).
    pub(crate) async fn open<T>(api: &str, req: &S3Request<T>, target: (&str, &str), potential: bool) -> S3Result<Read> {
        let (bucket, key) = target;
        let cx = Cx::of(api, req, bucket, key)?;
        if crypto::S3.IsRequested(&cx.shim.Header.to_header_map()) || crypto::S3KMS.IsRequested(&cx.shim.Header.to_header_map()) {
            return Err(cx.deny(ErrBadRequest));
        }
        let opts = getOpts(&cx.state.buckets, &cx.ctx, &cx.shim, bucket, key).await.map_err(|e| cx.fail(&e))?;
        let (bucket, key) = (bucket.to_string(), key.to_string());
        let rd = Read { cx, bucket, key, opts, rs: None, anonymous: req.credentials.is_none() };
        rd.authenticate(potential).await?;
        Ok(rd)
    }

    pub(crate) fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.cx.state)
    }

    async fn authenticate(&self, potential: bool) -> S3Result<()> {
        let cx = &self.cx;
        let mut code = authorizeRequestWith(&self.auth(), &cx.ctx, &cx.shim, policy::GetObjectAction).await;
        if code == ErrNone && potential {
            code = authorizeVersionedRequestWithPotentialTags(&cx.auth(), &cx.ctx, &cx.shim, (policy::GetObjectAction, &self.opts.VersionID)).await;
        }
        if code == ErrNone {
            return Ok(());
        }
        Err(self.cx.deny(self.refined(code).await))
    }

    /// An anonymous caller that may list the bucket learns that the key does not exist (404) instead of AccessDenied.
    pub(crate) async fn refined(&self, code: APIErrorCode) -> APIErrorCode {
        if !self.anonymous_may_list().await {
            return code;
        }
        match self.cx.objects.GetObjectInfo(&self.cx.ctx, &self.bucket, &self.key, self.opts.clone()).await {
            Err(e) if toAPIError(&self.cx.ctx, &e).Code == "NoSuchKey" => ErrNoSuchKey,
            _ => code,
        }
    }

    /// True for an anonymous caller that the bucket policy allows to list the bucket.
    pub(crate) async fn anonymous_may_list(&self) -> bool {
        if !self.anonymous {
            return false;
        }
        let listing = policy::BucketPolicyArgs {
            Action: policy::ListBucketAction,
            BucketName: self.bucket.clone(),
            ConditionValues: getConditionValues(&self.cx.state.iam, &self.cx.head, "", &auth::AnonymousCredentials()),
            IsOwner: false,
            ..Default::default()
        };
        self.cx.state.buckets.policy_sys.IsAllowed(listing).await
    }

    async fn trust_replication(&mut self) -> S3Result<()> {
        if !trust_replication_of(&mut self.cx, &self.bucket, &self.key).await {
            return Ok(());
        }
        let cx = &self.cx;
        self.opts = getOpts(&cx.state.buckets, &cx.ctx, &cx.shim, &self.bucket, &self.key).await.map_err(|e| cx.fail(&e))?;
        Ok(())
    }

    /// The `Range` header: refused together with a part number, a malformed one is ignored like S3 does, a range with the
    /// first byte after the last one is InvalidRange.
    fn range(&self) -> S3Result<Option<HTTPRangeSpec>> {
        let header = self.cx.shim.Header.Get(xhttp::Range);
        if header.is_empty() {
            return Ok(None);
        }
        if self.opts.PartNumber > 0 {
            return Err(self.cx.deny(ErrInvalidRangePartNumber));
        }
        match parseRequestRangeSpec(&header) {
            Ok(rs) => Ok(Some(rs)),
            Err(e) if s3lite_errkit::has(&e, &RequestError::InvalidRange) => Err(self.cx.deny(ErrInvalidRange)),
            Err(_) => Ok(None),
        }
    }

    /// Authorizes the read against the tags the stored object carries.
    pub(crate) async fn authorize_existing(&self, tags: &str) -> S3Result<()> {
        let version = &self.opts.VersionID;
        let auth = self.auth();
        let code = authorizeVersionedRequestWithExistingTags(&auth, &self.cx.ctx, &self.cx.shim, (policy::GetObjectAction, version), tags);
        match code.await {
            ErrNone => Ok(()),
            code => Err(self.cx.deny(code)),
        }
    }

    /// Authorizes after a failed read: with the stored tags when the object was read far enough to know them, else with
    /// every tag set the policies could depend on (an anonymous caller that may list the bucket sees NoSuchKey).
    pub(crate) async fn authorize_failed(&self, stored: Option<&str>, read_err: &Error) -> S3Result<()> {
        if let Some(tags) = stored {
            return self.authorize_existing(tags).await;
        }
        let cx = &self.cx;
        let missing = toAPIError(&cx.ctx, read_err).Code == "NoSuchKey";
        if self.anonymous && missing && authorizeBucketRequestWith(&self.auth(), &cx.ctx, &cx.shim, policy::ListBucketAction).await == ErrNone {
            return Ok(());
        }
        match authorizeVersionedRequestWithUnreadTags(&self.auth(), &cx.ctx, &cx.shim, (policy::GetObjectAction, &self.opts.VersionID), read_err).await {
            ErrNone => Ok(()),
            code => Err(cx.deny(code)),
        }
    }

    /// Applies the expiry rule of the bucket lifecycle to an object that is read: an expired object is removed and
    /// answers NoSuchKey, unless the rule only drops the restored copy of a tiered object.
    pub(crate) async fn expire_on_read(&self, oi: &ObjectInfo, src: lcEventSrc) -> S3Result<()> {
        let cx = &self.cx;
        let state = cx.state;
        let Ok(lc) = state.ilm.lifecycle_sys.Get(&self.bucket).await else { return Ok(()) };
        let locks = state.buckets.bucket_object_lock_sys.Get(&self.bucket).await.map_err(|e| cx.fail(&e))?;
        let repl = getReplicationConfig(&state.buckets, &cx.ctx, &self.bucket).await.map_err(|e| cx.fail(&e))?;
        let event = evalActionFromLifecycle(&cx.ctx, lc, locks, repl.as_ref(), oi.clone()).await;
        let (info, event) = recheckReadExpiry(state, &cx.ctx, &cx.objects, oi.clone(), event).await;
        if !event.Action.Delete() {
            return Ok(());
        }
        applyExpiryRule(&state.ilm, event.clone(), src, info);
        if event.Action.DeleteRestored() {
            return Ok(());
        }
        Err(cx.deny(ErrNoSuchKey))
    }

    /// Queues the object for replication healing (the old handlers do it for every local read).
    pub(crate) async fn queue_heal(&self, oi: &ObjectInfo) {
        QueueReplicationHeal(self.cx.state, &self.cx.ctx, &self.bucket, oi.clone(), 0).await;
    }

    /// Drops the retention and legal-hold metadata the caller may not read.
    pub(crate) async fn filter_lock(&self, oi: &mut ObjectInfo) {
        let cx = &self.cx;
        let retention = authorizeRequestWith(&self.auth(), &cx.ctx, &cx.shim, policy::GetObjectRetentionAction).await;
        let hold = authorizeRequestWith(&self.auth(), &cx.ctx, &cx.shim, policy::GetObjectLegalHoldAction).await;
        oi.UserDefined = objectlock::FilterObjectLockMetadata(&oi.UserDefined, retention != ErrNone, hold != ErrNone);
    }

    /// The header block of a successful read: checksums when asked for, tag count, the standard object headers, the
    /// parts count of a part request and the `response-*` overrides.
    pub(crate) async fn object_headers(&mut self, w: &mut dyn ResponseWriter, oi: &ObjectInfo) -> S3Result<()> {
        let cx = &self.cx;
        if cx.shim.Header.Get(xhttp::AmzChecksumMode) == "ENABLED" && self.rs.is_none() {
            // S3 silently drops checksums on range requests.
            let checksums = oi.decryptChecksums(&cx.state.cfg, self.opts.PartNumber, &cx.shim.Header).await.0.unwrap_or_default();
            crate::reply::set_headers(w, |h| hash::AddChecksumHeader(h, &checksums));
        }
        let tagged = !oi.UserTags.is_empty();
        self.opts.TaggingCount = tagged && canReturnObjectTagsHeader(&cx.auth(), &cx.ctx, &cx.shim, &self.opts.VersionID, &oi.UserTags).await;
        setObjectHeaders(&HeaderEnv { app: cx.state, ctx: &cx.ctx }, w, oi.clone(), self.rs.clone(), self.opts.clone()).await.map_err(|e| cx.fail(&e))?;
        if self.opts.PartNumber > 0 && !oi.Parts.is_empty() {
            setPartsCountHeaders(w, oi);
        }
        response_overrides(w, &cx.shim.Form);
        Ok(())
    }

    /// The notification event of a successful read.
    pub(crate) async fn event_args(&self, name: event::Name, oi: &ObjectInfo, w: &mut dyn ResponseWriter) -> eventArgs {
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
        let mut e = self.cx.fail(err);
        e.set_headers(headers);
        e
    }
}

/// A request that carries replication markers is trusted when the caller may replicate the object: the context and the
/// request then carry the trust. True when the request is trusted.
pub(crate) async fn trust_replication_of(cx: &mut Cx, bucket: &str, key: &str) -> bool {
    if !hasReplicationMarkerHeader(&cx.shim.Header) {
        return false;
    }
    let marked = hasReplicationMarker(&cx.shim.Header);
    let trusted = marked && replicationPermissionAllowed(&cx.auth(), &cx.ctx, &cx.shim, ObjRef { bucket, object: key }, policy::ReplicateObjectAction).await;
    let (ctx, shim) = applyReplicationTrust(&cx.ctx, &cx.shim, trusted, trusted);
    cx.ctx = ctx;
    cx.shim = shim;
    trusted
}

/// The notification event of an object access; the request ids of the reply are put into the response headers first.
pub(crate) async fn access_event(cx: &Cx, bucket: &str, name: event::Name, reply: (&ObjectInfo, &mut dyn ResponseWriter)) -> eventArgs {
    let (oi, w) = reply;
    if let Some(info) = logger::GetReqInfo(&cx.ctx) {
        w.Header().Set(xhttp::AmzRequestID, &info.RequestID);
    }
    w.Header().Set(xhttp::AmzRequestHostID, cx.state.rt.local_node_name_hex.read().clone());
    eventArgs {
        EventName: name,
        BucketName: bucket.to_string(),
        Object: oi.clone(),
        ReqParams: event_params(cx.state, &cx.ctx, &cx.shim),
        RespElements: extractRespElements(w),
        UserAgent: cx.shim.UserAgent(),
        Host: handlers::GetSourceIP(&cx.shim),
    }
}

/// `setHeadGetRespHeaders`: the `response-*` query parameters replace the stored headers.
fn response_overrides(w: &mut dyn ResponseWriter, form: &s3lite_urlkit::Values) {
    for (param, header) in RESPONSE_OVERRIDES {
        let values = form.iter().find(|(k, _)| k.eq_ignore_ascii_case(param)).map(|(_, v)| v.join(","));
        if let Some(v) = values {
            w.Header().Set(header, v);
        }
    }
}

/// The replication state of a delete marker or a purged version, and the marker flags S3 shows for a deleted version.
/// With `exclusive` the purge status wins over the marker status (HeadObject), else both are shown (GetObject).
fn marker_headers(h: &mut HeaderMap, oi: &ObjectInfo, exclusive: bool) {
    let purge = !oi.VersionPurgeStatus.Empty();
    if purge {
        put(h, xhttp::SrvDeleteReplicationStatus, &oi.VersionPurgeStatus.to_string());
    }
    if !oi.ReplicationStatus.Empty() && oi.DeleteMarker && !(exclusive && purge) {
        put(h, xhttp::SrvDeleteMarkerReplicationStatus, &oi.ReplicationStatus.to_string());
    }
    if !oi.VersionID.is_empty() && oi.DeleteMarker {
        put(h, xhttp::AmzVersionID, &oi.VersionID);
        put(h, xhttp::AmzDeleteMarker, &oi.DeleteMarker.to_string());
    }
}

pub(crate) fn put(h: &mut HeaderMap, name: &str, value: &str) {
    let name = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes());
    if let (Ok(name), Ok(value)) = (name, HeaderValue::from_str(value)) {
        h.insert(name, value);
    }
}

/// The SSE response headers of an encrypted object (the SSE-C ones repeat the algorithm and key digest of the request).
pub(crate) fn sse_headers(w: &mut dyn ResponseWriter, h: &nh::Header, oi: &ObjectInfo) {
    let meta = &oi.UserDefined;
    if crypto::S3KMS.IsEncrypted(meta) {
        w.Header().Set(xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionKMS);
        w.Header().Set(xhttp::AmzServerSideEncryptionKmsID, oi.KMSKeyID());
        if let Some(context) = meta.get(crypto::MetaContext) {
            w.Header().Set(xhttp::AmzServerSideEncryptionKmsContext, context);
        }
    } else if crypto::S3.IsEncrypted(meta) {
        w.Header().Set(xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionAES);
    } else if crypto::SSEC.IsEncrypted(meta) {
        w.Header().Set(xhttp::AmzServerSideEncryptionCustomerAlgorithm, h.Get(xhttp::AmzServerSideEncryptionCustomerAlgorithm));
        w.Header().Set(xhttp::AmzServerSideEncryptionCustomerKeyMD5, h.Get(xhttp::AmzServerSideEncryptionCustomerKeyMD5));
    }
}
