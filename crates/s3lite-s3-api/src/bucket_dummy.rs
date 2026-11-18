//! The bucket sub-resources s3.lite answers with fixed content: ACL (always the owner with full control, only `private` can
//! be set), website, acceleration, request payment and logging. Each first checks that the bucket exists.
use crate::ctx::Cx;
use crate::errors::from_code;
use crate::list_common::owner;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_types::reloc::api_errors::{ERR_MALFORMED_XML, ERR_NO_SUCH_WEBSITE_CONFIGURATION, ERR_NOT_IMPLEMENTED};
use s3s::dto::{
    AccessControlPolicy, DeleteBucketWebsiteInput, DeleteBucketWebsiteOutput, GetBucketAccelerateConfigurationInput,
    GetBucketAccelerateConfigurationOutput, GetBucketAclInput, GetBucketAclOutput, GetBucketLoggingInput,
    GetBucketLoggingOutput, GetBucketRequestPaymentInput,
    GetBucketRequestPaymentOutput, GetBucketWebsiteInput, GetBucketWebsiteOutput, Grant, Grantee, Payer, Permission,
    Owner, PutBucketAclInput, PutBucketAclOutput, Type,
};
use s3s::{S3Request, S3Response, S3Result};

/// The answer for a bucket that is not there comes before anything else.
async fn exists<T>(api: &str, request: &S3Request<T>, bucket: &str) -> S3Result<Cx> {
    let context = Cx::of(api, request, bucket, "")?;
    context.objects.get_bucket_info(&context.ctx, bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    Ok(context)
}

pub(crate) async fn get_bucket_acl(request: S3Request<GetBucketAclInput>) -> S3Result<S3Response<GetBucketAclOutput>> {
    exists("GetBucketACL", &request, &request.input.bucket).await?;
    let (grants, who) = owner_grants();
    Ok(S3Response::new(GetBucketAclOutput { grants: Some(grants), owner: Some(who) }))
}

/// The one grant every bucket and object has: full control of its owner.
pub(crate) fn owner_grants() -> (Vec<Grant>, Owner) {
    let who = owner();
    let grantee = Grantee {
        id: who.id.clone(),
        display_name: who.display_name.clone(),
        email_address: None,
        uri: None,
        type_: Type::from(Type::CANONICAL_USER.to_string()),
    };
    let full = Grant { grantee: Some(grantee), permission: Some(Permission::from(Permission::FULL_CONTROL.to_string())) };
    (vec![full], who)
}

pub(crate) async fn put_bucket_acl(request: S3Request<PutBucketAclInput>) -> S3Result<S3Response<PutBucketAclOutput>> {
    let context = exists("PutBucketACL", &request, &request.input.bucket).await?;
    let canned = request.input.acl.as_ref().map(|acl| acl.as_str());
    accept_acl(&context, canned, request.input.access_control_policy.as_ref())?;
    Ok(S3Response::new(PutBucketAclOutput::default()))
}

/// Only the private ACL can be set: a canned `private`, or a document whose first grant is the full control.
pub(crate) fn accept_acl(context: &Cx, canned: Option<&str>, document: Option<&AccessControlPolicy>) -> S3Result<()> {
    match (canned, document) {
        (Some("private"), _) => Ok(()),
        (Some(_), _) => Err(context.deny(ERR_NOT_IMPLEMENTED)),
        (None, Some(document)) => full_control(context, document),
        (None, None) => Err(from_code(ERR_MALFORMED_XML)),
    }
}

fn full_control(context: &Cx, document: &AccessControlPolicy) -> S3Result<()> {
    let first = document.grants.as_ref().and_then(|grant| grant.first());
    match first.and_then(|grant| grant.permission.as_ref()) {
        Some(permission) if permission.as_str() == Permission::FULL_CONTROL => Ok(()),
        _ => Err(context.deny(ERR_NOT_IMPLEMENTED)),
    }
}

pub(crate) async fn get_bucket_website(
    request: S3Request<GetBucketWebsiteInput>,
) -> S3Result<S3Response<GetBucketWebsiteOutput>> {
    let context = exists("GetBucketWebsite", &request, &request.input.bucket).await?;
    Err(context.deny(ERR_NO_SUCH_WEBSITE_CONFIGURATION))
}

pub(crate) async fn delete_bucket_website(
    _req: S3Request<DeleteBucketWebsiteInput>,
) -> S3Result<S3Response<DeleteBucketWebsiteOutput>> {
    Ok(S3Response::new(DeleteBucketWebsiteOutput::default()))
}

pub(crate) async fn get_bucket_accelerate_configuration(
    request: S3Request<GetBucketAccelerateConfigurationInput>,
) -> S3Result<S3Response<GetBucketAccelerateConfigurationOutput>> {
    exists("GetBucketAccelerate", &request, &request.input.bucket).await?;
    Ok(S3Response::new(GetBucketAccelerateConfigurationOutput::default()))
}

pub(crate) async fn get_bucket_request_payment(
    request: S3Request<GetBucketRequestPaymentInput>,
) -> S3Result<S3Response<GetBucketRequestPaymentOutput>> {
    exists("GetBucketRequestPayment", &request, &request.input.bucket).await?;
    Ok(S3Response::new(GetBucketRequestPaymentOutput { payer: Some(Payer::from(Payer::BUCKET_OWNER.to_string())) }))
}

pub(crate) async fn get_bucket_logging(request: S3Request<GetBucketLoggingInput>) -> S3Result<S3Response<GetBucketLoggingOutput>> {
    exists("GetBucketLogging", &request, &request.input.bucket).await?;
    Ok(S3Response::new(GetBucketLoggingOutput::default()))
}
