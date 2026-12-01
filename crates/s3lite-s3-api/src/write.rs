//! What the write operations (PutObject, CreateMultipartUpload, UploadPart, CompleteMultipartUpload) share: the request as
//! the legacy helpers read it, the caller, the replication trust of the request, the PUT-style authorization (request tags,
//! retention and legal-hold permissions) and the default bucket encryption.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::ReqHead;
use crate::access::Caller;
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_services::cmd::{
    AppState, ObjRef, apply_replication_trust, enforce_bucket_quota_hard, evaluate_replication_trust, extract_replication_metadata_from_mime, has_replication_request_headers,
    is_put_action_allowed_caller_with, AuthCtx, PutCaller,
};
use s3lite_services::internal::auth;

use s3lite_services::internal::bucket::encryption as sse;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_services::internal::bucket::replication;
use s3lite_types::cmd::BucketSSEConfigNotFound;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_ACCESS_DENIED, ERR_NONE, ERR_REPLICATION_PERMISSION_CHECK_ERROR};
use s3lite_types::reloc::api_errors::ERR_INVALID_STORAGE_CLASS;
use s3lite_types::reloc::replication::{REPLICA_STATUS, REPLICA_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use s3s::{S3Request, S3Result};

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
    pub head: ReqHead,
    pub caller: Caller,
    pub bucket: String,
    pub key: String,
    pub trust: Trust,
    /// The process state, resolved once per request.
    pub state: &'static AppState,
    pub host: HostPorts<'static>,
}

impl Write {
    pub(crate) fn open<T>(request: &S3Request<T>, bucket: &str, key: &str) -> Write {
        let context = Cx::of(request);
        let head = (*context.head).clone();
        let state = context.state;
        // the access hook (or the form) put the caller there; a request without credentials carries the anonymous one
        let caller = request.extensions.get::<Caller>().cloned().unwrap_or(Caller { cred: auth::Credentials::default(), owner: false });
        Write { host: context.host, cx: context, head, caller, bucket: bucket.to_string(), key: key.to_string(), trust: Trust::default(), state }
    }

    pub(crate) fn fail(&self, err: &anyhow::Error) -> s3s::S3Error {
        self.cx.fail(err)
    }

    /// PUT-style authorization of an action on the target, with the request tags the condition keys see.
    pub(crate) async fn allowed(&self, action: policy::Action, tags: Option<&str>) -> S3Result<()> {
        let who = PutCaller {
            bucket_name: &self.bucket,
            object_name: &self.key,
            request_tags: tags,
            cred: &self.caller.cred,
            owner: self.caller.owner,
        };
        match is_put_action_allowed_caller_with(&AuthCtx::of(self.state), &self.head, action, who).await {
            code if code == ERR_NONE => Ok(()),
            code => Err(from_code(code)),
        }
    }

    /// Decides whether the request may carry replication semantics; a probe of the replication settings may not write data.
    pub(crate) async fn evaluate_trust(&mut self) -> S3Result<()> {
        let (trusted, replica, error) =
            evaluate_replication_trust(&self.cx.auth(), &self.cx.ctx, &self.head, ObjRef { bucket: &self.bucket, object: &self.key }, policy::REPLICATE_OBJECT_ACTION).await;
        if error != ERR_NONE {
            return Err(from_code(error));
        }
        self.trust = Trust { trusted, replica };
        Ok(())
    }

    pub(crate) fn refuse_replication_probe(&self) -> S3Result<()> {
        if self.head.headers.contains_key(xhttp::SRV_SOURCE_REPLICATION_CHECK) {
            return Err(from_code(ERR_REPLICATION_PERMISSION_CHECK_ERROR));
        }
        Ok(())
    }

    /// Binds the context and the request to the trust decision (an untrusted request loses the internal headers).
    pub(crate) fn apply_trust(&mut self) {
        if has_replication_request_headers(&self.head.headers) {
            let (ctx, head) = apply_replication_trust(&self.cx.ctx, &self.head, self.trust.trusted, self.trust.replica);
            self.cx.ctx = ctx;
            self.head = head;
        }
    }

    /// The code form of `allowed` for the helpers that take a permission verdict as an argument.
    pub(crate) async fn allowed_code(&self, action: policy::Action) -> APIErrorCode {
        match self.allowed(action, None).await {
            Ok(()) => ERR_NONE,
            Err(_) => ERR_ACCESS_DENIED,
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
    pub(crate) fn replica_metadata(&self, metadata: &mut HashMap<String, String>) {
        if !self.trust.replica {
            metadata.remove(xhttp::AMZ_BUCKET_REPLICATION_STATUS);
            return;
        }
        let headers = xhttp::hdr::go_map(&self.head.headers);
        crate::sure::sure(extract_replication_metadata_from_mime(&self.cx.ctx, Some(&headers), metadata));
        let (prefix, replica) = (RESERVED_METADATA_PREFIX_LOWER, replication::REPLICA.to_string());
        metadata.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), replica.clone());
        metadata.insert(format!("{prefix}{REPLICA_STATUS}"), replica);
        metadata.insert(format!("{prefix}{REPLICA_TIMESTAMP}"), utc_now().to_rfc3339_nano());
    }

    pub(crate) async fn enforce_quota(&self, size: i64) -> S3Result<()> {
        enforce_bucket_quota_hard(&self.state.buckets, &self.cx.ctx, &self.bucket, size).await.map_err(|error| self.fail(&error))
    }

    /// The bucket default encryption (and the auto-encryption of the deployment) as request headers.
    pub(crate) async fn apply_default_encryption(&mut self) -> S3Result<()> {
        let state = self.state;
        let config = match state.buckets.bucket_sse_config_sys.get_value(&self.bucket).await {
            Ok(config) => config,
            Err(error) if s3lite_errkit::find::<_, BucketSSEConfigNotFound>(&error).is_some() => None,
            Err(error) => return Err(self.fail(&error)),
        };
        let options = sse::ApplyOptions { auto_encrypt: state.host_ports().etcd.auto_encryption(), ..Default::default() };
        sse::BucketSSEConfig::apply(config.as_ref(), &mut self.head.headers, options);
        Ok(())
    }
}

/// Validates the same header or query value that object metadata will store.
pub(crate) fn check_storage_class(head: &ReqHead) -> S3Result<()> {
    let (class, _) = s3lite_services::cmd::get_request_header_or_query_value(head, xhttp::AMZ_STORAGE_CLASS);
    if !class.is_empty() && !storageclass::is_valid(&class) {
        return Err(from_code(ERR_INVALID_STORAGE_CLASS));
    }
    Ok(())
}

#[cfg(test)]
#[path = "write_encryption_tests.rs"]
mod encryption_tests;
