//! GetObjectAcl and PutObjectAcl: dummy calls like the old handlers. The object must exist; the ACL is always the owner with
//! full control, and a change is accepted only when it asks for exactly that (the private canned ACL, or a policy whose first
//! grant is FULL_CONTROL). Both are authorized as the bucket policy actions (the old handlers re-purposed them).
use crate::ctx::Cx;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{authorize_request_with, AuthCtx};
use s3lite_services::internal::{http as xhttp, logger};
use s3lite_services::pkg::policy;
use s3lite_types::reloc::api_errors::{ERR_MALFORMED_XML, ERR_NONE, ERR_NOT_IMPLEMENTED};
use s3s::dto::{
    GetObjectAclInput, GetObjectAclOutput, Grant, Grantee, Owner, Permission, PutObjectAclInput, PutObjectAclOutput, Type,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn get_object_acl(request: S3Request<GetObjectAclInput>) -> S3Result<S3Response<GetObjectAclOutput>> {
    let i = &request.input;
    let context = Cx::of("GetObjectACL", &request, &i.bucket, &i.key)?;
    allow(&context, policy::GET_BUCKET_POLICY_ACTION).await?;
    require_object(&context, &i.bucket, &i.key).await?;
    let owner = Owner { display_name: Some(String::new()), id: Some(String::new()) };
    let full = Grant {
        grantee: Some(Grantee { display_name: None, email_address: None, id: None, type_: Type::from_static(Type::CANONICAL_USER), uri: None }),
        permission: Some(Permission::from_static(Permission::FULL_CONTROL)),
    };
    Ok(S3Response::new(GetObjectAclOutput { grants: Some(vec![full]), owner: Some(owner), ..Default::default() }))
}

pub(crate) async fn put_object_acl(request: S3Request<PutObjectAclInput>) -> S3Result<S3Response<PutObjectAclOutput>> {
    let i = &request.input;
    let context = Cx::of("PutObjectACL", &request, &i.bucket, &i.key)?;
    allow(&context, policy::PUT_BUCKET_POLICY_ACTION).await?;
    require_object(&context, &i.bucket, &i.key).await?;
    let canned = context.head.value(xhttp::AMZ_ACL);
    if canned.is_empty() {
        check_policy(&context, i)?;
    } else if canned != "private" {
        return Err(context.deny(ERR_NOT_IMPLEMENTED));
    }
    Ok(S3Response::new(PutObjectAclOutput::default()))
}

/// The ACLs are dummies: the permission check is made against the bucket (not the object), as the old handlers did.
async fn allow(context: &Cx, action: policy::Action) -> S3Result<()> {
    if let Some(info) = logger::get_req_info(&context.ctx) {
        info.set_object_name(String::new());
    }
    match authorize_request_with(&AuthCtx::of(context.state), &context.ctx, &context.head, action).await {
        ERR_NONE => Ok(()),
        code => Err(context.deny(code)),
    }
}

async fn require_object(context: &Cx, bucket: &str, key: &str) -> S3Result<()> {
    context.objects.get_object_info(&context.ctx, bucket, key, ObjectOptions::default()).await.map(|_| ()).map_err(|error| context.fail(&error))
}

/// Without the canned ACL header the body must grant FULL_CONTROL first.
fn check_policy(context: &Cx, input: &PutObjectAclInput) -> S3Result<()> {
    let Some(policy) = &input.access_control_policy else {
        return Err(context.deny(ERR_MALFORMED_XML));
    };
    let first = policy.grants.as_ref().and_then(|grant| grant.first());
    let full = first.and_then(|grant| grant.permission.as_ref()).is_some_and(|permission| permission.as_str() == Permission::FULL_CONTROL);
    if full { Ok(()) } else { Err(context.deny(ERR_NOT_IMPLEMENTED)) }
}
