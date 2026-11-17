//! What the write operations (PutObject, CreateMultipartUpload, UploadPart, CompleteMultipartUpload) share: the request as
//! the legacy helpers read it, the caller, the replication trust of the request, the PUT-style authorization (request tags,
//! retention and legal-hold permissions) and the default bucket encryption.
use crate::access::Caller;
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_services::cmd::{
    AppState, ObjRef, applyReplicationTrust, enforceBucketQuotaHard, evaluateReplicationTrust, extractReplicationMetadataFromMime, hasReplicationRequestHeaders,
    isPutActionAllowedCallerWith, AuthCtx, PutCaller,
};
use s3lite_services::internal::auth;
use s3lite_services::internal::crypto::{self, Type as _};
use s3lite_services::internal::bucket::encryption as sse;
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_services::vendor::net_http as nh;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_services::internal::bucket::replication;
use s3lite_types::reloc::api_errors::{APIErrorCode, ErrAccessDenied, ErrInsecureSSECustomerRequest, ErrNone, ErrReplicationPermissionCheckError};
use s3lite_types::reloc::replication::{ReplicaStatus, ReplicaTimestamp};
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
use std::collections::HashMap;
use s3s::{S3Request, S3Result};
use std::sync::atomic::Ordering;

/// What the replication trust evaluation decided for the request.
#[derive(Clone, Copy, Default)]
pub(crate) struct Trust {
    /// The internal replication marker came from a principal that may replicate.
    pub trusted: bool,
    /// The request also declares REPLICA status.
    pub replica: bool,
}

pub(crate) struct Write {
    pub cx: Cx,
    /// The request as the option builders read it (default encryption and the replication trust act on this copy).
    pub shim: nh::Request,
    pub caller: Caller,
    pub bucket: String,
    pub key: String,
    pub trust: Trust,
    /// The process state, resolved once per request.
    pub state: &'static AppState,
}

/// SSE-C keys travel in request headers: they are accepted over TLS only.
fn refuse_insecure_ssec(state: &AppState, shim: &nh::Request) -> S3Result<()> {
    let ssec = crypto::SSEC.IsRequested(&shim.Header.to_header_map()) || crypto::SSECopy.IsRequested(&shim.Header.to_header_map());
    if ssec && !state.rt.is_tls.load(Ordering::SeqCst) {
        return Err(from_code(ErrInsecureSSECustomerRequest));
    }
    Ok(())
}

impl Write {
    pub(crate) fn open<T>(api: &str, req: &S3Request<T>, bucket: &str, key: &str) -> S3Result<Write> {
        let cx = Cx::of(api, req, bucket, key)?;
        let shim = cx.shim.clone();
        let state = cx.state;
        refuse_insecure_ssec(state, &shim)?;
        let caller = req.extensions.get::<Caller>().cloned().unwrap_or_else(|| Caller { cred: auth::Credentials::default(), owner: false });
        Ok(Write { cx, shim, caller, bucket: bucket.to_string(), key: key.to_string(), trust: Trust::default(), state })
    }

    pub(crate) fn fail(&self, err: &anyhow::Error) -> s3s::S3Error {
        self.cx.fail(err)
    }

    /// PUT-style authorization of an action on the target, with the request tags the condition keys see.
    pub(crate) async fn allowed(&self, action: policy::Action, tags: Option<&str>) -> S3Result<()> {
        let who = PutCaller {
            bucketName: &self.bucket,
            objectName: &self.key,
            requestTags: tags,
            cred: &self.caller.cred,
            owner: self.caller.owner,
        };
        match isPutActionAllowedCallerWith(&AuthCtx::of(self.state), &self.shim, action, who).await {
            e if e == ErrNone => Ok(()),
            e => Err(from_code(e)),
        }
    }

    /// Decides whether the request may carry replication semantics; a probe of the replication settings may not write data.
    pub(crate) async fn evaluate_trust(&mut self) -> S3Result<()> {
        let (trusted, replica, err) =
            evaluateReplicationTrust(&self.cx.auth(), &self.cx.ctx, &self.shim, ObjRef { bucket: &self.bucket, object: &self.key }, policy::ReplicateObjectAction).await;
        if err != ErrNone {
            return Err(from_code(err));
        }
        self.trust = Trust { trusted, replica };
        Ok(())
    }

    pub(crate) fn refuse_replication_probe(&self) -> S3Result<()> {
        if self.shim.Header.contains_key(xhttp::SrvSourceReplicationCheck) {
            return Err(from_code(ErrReplicationPermissionCheckError));
        }
        Ok(())
    }

    /// Binds the context and the request to the trust decision (an untrusted request loses the internal headers).
    pub(crate) fn apply_trust(&mut self) {
        if hasReplicationRequestHeaders(&self.shim.Header) {
            let (ctx, shim) = applyReplicationTrust(&self.cx.ctx, &self.shim, self.trust.trusted, self.trust.replica);
            self.cx.ctx = ctx;
            self.shim = shim;
        }
    }

    /// The code form of `allowed` for the helpers that take a permission verdict as an argument.
    pub(crate) async fn allowed_code(&self, action: policy::Action) -> APIErrorCode {
        match self.allowed(action, None).await {
            Ok(()) => ErrNone,
            Err(_) => ErrAccessDenied,
        }
    }

    /// Everything that has to hold before the body is read: replication trust (and the probe refusal), the bucket quota.
    pub(crate) async fn admit(&mut self, size: i64) -> S3Result<()> {
        self.evaluate_trust().await?;
        self.refuse_replication_probe()?;
        self.enforce_quota(size).await?;
        self.apply_trust();
        Ok(())
    }

    /// The replica markers of a trusted replica write; any other request cannot claim REPLICA status.
    pub(crate) fn replica_metadata(&self, metadata: &mut HashMap<String, String>) -> S3Result<()> {
        if !self.trust.replica {
            metadata.remove(xhttp::AmzBucketReplicationStatus);
            return Ok(());
        }
        extractReplicationMetadataFromMime(&self.cx.ctx, Some(&self.shim.Header), metadata).map_err(|e| self.fail(&e))?;
        let (prefix, replica) = (ReservedMetadataPrefixLower, replication::Replica.to_string());
        metadata.insert(xhttp::AmzBucketReplicationStatus.to_string(), replica.clone());
        metadata.insert(format!("{prefix}{ReplicaStatus}"), replica);
        metadata.insert(format!("{prefix}{ReplicaTimestamp}"), UTCNow().to_rfc3339_nano());
        Ok(())
    }

    pub(crate) async fn enforce_quota(&self, size: i64) -> S3Result<()> {
        enforceBucketQuotaHard(&self.state.buckets, &self.cx.ctx, &self.bucket, size).await.map_err(|e| self.fail(&e))
    }

    /// The bucket default encryption (and the auto-encryption of the deployment) as request headers.
    pub(crate) async fn apply_default_encryption(&mut self) {
        let state = self.state;
        let config = state.buckets.bucket_sse_config_sys.Get(&self.bucket).await.unwrap_or(None);
        let opts = sse::ApplyOptions { AutoEncrypt: state.cfg.auto_encryption.load(Ordering::SeqCst), ..Default::default() };
        let mut headers = self.shim.Header.to_header_map();
        sse::BucketSSEConfig::Apply(config.as_ref(), &mut headers, opts);
        self.shim.Header.set_from_header_map(&headers);
    }
}
