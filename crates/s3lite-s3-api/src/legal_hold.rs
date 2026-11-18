//! PutObjectLegalHold and GetObjectLegalHold like the old handlers (the shared steps are in `retention`).
use crate::ctx::Cx;
use crate::delete_multi::require_checksum;
use crate::delete_scope::Scope;
use crate::errors::from_api;
use crate::retention::{require_bucket, require_lock, stamp};
use crate::tagging::Target;
use s3lite_ports::cmd::object_api_interface::EvalMetadataFn;
use s3lite_services::cmd::ErrorCodeMapExt;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::{event, http as xhttp};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_MALFORMED_XML, ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION};
use s3lite_types::reloc::replication::OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP;
use s3s::dto::{
    GetObjectLegalHoldInput, GetObjectLegalHoldOutput, ObjectLockLegalHold, ObjectLockLegalHoldStatus, PutObjectLegalHoldInput,
    PutObjectLegalHoldOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

pub(crate) async fn put_object_legal_hold(req: S3Request<PutObjectLegalHoldInput>) -> S3Result<S3Response<PutObjectLegalHoldOutput>> {
    let i = &req.input;
    let cx = Cx::of("PutObjectLegalHold", &req, &i.bucket, &i.key)?;
    require_bucket(&cx, &i.bucket).await?;
    require_checksum(&cx)?;
    require_lock(&cx, &i.bucket).await?;
    let hold = parse(i.legal_hold.as_ref())?;
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let oi = target.write_metadata(hold_fn(&target, hold)).await?;
    target.settle(event::OBJECT_CREATED_PUT_LEGAL_HOLD, &oi).await;
    Ok(S3Response::new(PutObjectLegalHoldOutput::default()))
}

pub(crate) async fn get_object_legal_hold(req: S3Request<GetObjectLegalHoldInput>) -> S3Result<S3Response<GetObjectLegalHoldOutput>> {
    let i = &req.input;
    let cx = Cx::of("GetObjectLegalHold", &req, &i.bucket, &i.key)?;
    require_lock(&cx, &i.bucket).await?;
    let target = Target::open(cx, &i.bucket, &i.key).await?;
    let oi = target.read_info().await?;
    let hold = objectlock::get_object_legal_hold_meta(&oi.user_defined);
    if hold.is_blank() {
        return Err(target.cx.deny(ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION));
    }
    target.announce(event::OBJECT_ACCESSED_GET_LEGAL_HOLD, &oi).await;
    let shown = ObjectLockLegalHold { status: Some(ObjectLockLegalHoldStatus::from(hold.status.to_string())) };
    Ok(S3Response::new(GetObjectLegalHoldOutput { legal_hold: Some(shown) }))
}

/// The legal hold of the request: its status must be ON or OFF.
fn parse(hold: Option<&ObjectLockLegalHold>) -> S3Result<objectlock::ObjectLegalHold> {
    let status = hold.and_then(|h| h.status.as_ref()).map(|s| s.as_str().to_string()).unwrap_or_default();
    let parsed = objectlock::ObjectLegalHold { status: objectlock::LegalHoldStatus(status), ..Default::default() };
    if parsed.status.valid() {
        return Ok(parsed);
    }
    let mut api = ERROR_CODES.to_api_err(ERR_MALFORMED_XML);
    api.description = "the legal hold status must be ON or OFF".to_string();
    Err(from_api(api))
}

/// The metadata callback of a legal-hold change: the status, a monotonic timestamp and the replication decision.
fn hold_fn(target: &Target, hold: objectlock::ObjectLegalHold) -> EvalMetadataFn {
    let (scope, opts) = (Scope::new(&target.cx, &target.bucket, &target.key), target.opts.clone());
    Arc::new(move |mut oi: ObjectInfo, _gerr: Option<anyhow::Error>| {
        let (scope, opts, hold) = (scope.clone(), opts.clone(), hold.clone());
        Box::pin(async move {
            let key = xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase();
            oi.user_defined.insert(key, hold.status.to_string().to_uppercase());
            stamp(&mut oi, OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP);
            let dsc = scope.mark_replication(&mut oi, &opts).await;
            (oi, dsc, None)
        })
    })
}
