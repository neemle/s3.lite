use s3lite_api::cmd::*;
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, ZipBuf};
use s3lite_api::internal::config::Config;
use s3lite_api::admin_types;
use s3lite_api::pkg::policy;
use s3lite_time::Timestamp;
use tower::ServiceExt;

pub(super) const BASE: &str = "/api/v1";

/// Every route: method, path with the query its patterns need.
pub(super) const ROUTES: &[(&str, &str)] = &[
    ("GET", "/account"),
    ("GET", "/users?bucket=photos"),
    ("GET", "/users"),
    ("GET", "/users/alice"),
    ("PUT", "/users/alice"),
    ("DELETE", "/users/alice"),
    ("PUT", "/users/alice/status?status=disabled"),
    ("GET", "/groups"),
    ("GET", "/groups/staff"),
    ("PUT", "/groups/staff/members"),
    ("PUT", "/groups/staff/status?status=enabled"),
    ("GET", "/policies?bucket=photos"),
    ("GET", "/policies"),
    ("GET", "/policies/readonly"),
    ("PUT", "/policies/readonly"),
    ("DELETE", "/policies/readonly"),
    ("PUT", "/policy-mappings?policyName=readonly&userOrGroup=alice&isGroup=false"),
    ("GET", "/policy-mappings?user=alice"),
    ("POST", "/policy-mappings/attach"),
    ("PUT", "/service-accounts"),
    ("GET", "/service-accounts"),
    ("GET", "/service-accounts/svc1"),
    ("POST", "/service-accounts/svc1"),
    ("DELETE", "/service-accounts/svc1"),
    ("GET", "/temporary-accounts/sts1"),
    ("GET", "/access-keys?listType=all"),
    ("GET", "/access-keys/AKIA"),
    ("DELETE", "/tokens/ldap"),
    ("GET", "/iam/export"),
    ("PUT", "/iam/import"),
    ("GET", "/identity-providers/openid"),
    ("GET", "/identity-providers/openid/dex1"),
    ("PUT", "/identity-providers/openid/dex1"),
    ("POST", "/identity-providers/openid/dex1"),
    ("DELETE", "/identity-providers/openid/dex1"),
    ("PUT", "/ldap/service-accounts"),
    ("GET", "/ldap/access-keys?userDN=uid%3Dalice"),
    ("GET", "/ldap/access-keys?listType=all"),
    ("GET", "/ldap/policy-mappings"),
    ("POST", "/ldap/policy-mappings/attach"),
    ("GET", "/openid/access-keys?listType=all"),
];

/// The routes whose query patterns need a parameter that the request leaves out.
pub(super) const NEEDS_QUERY: &[(&str, &str)] = &[
    ("PUT", "/users/alice/status"),
    ("PUT", "/groups/staff/status"),
    ("GET", "/access-keys"),
    ("GET", "/ldap/access-keys"),
    ("GET", "/openid/access-keys"),
];

/// Paths of the admin_types protocol that this API does not serve any more.
pub(super) const OLD_PATHS: &[(&str, &str)] = &[
    ("GET", "/minio/admin/v3/list-users"),
    ("PUT", "/minio/admin/v3/add-user?accessKey=alice"),
    ("GET", "/minio/admin/v3/accountinfo"),
    ("PUT", "/minio/admin/v3/import-iam"),
    ("PUT", "/minio/admin/v3/import-iam-v2"),
    ("GET", "/minio/admin/v3/idp-config/openid"),
    ("GET", "/minio/admin/v3/idp/ldap/list-access-keys-bulk?listType=all"),
    ("POST", "/minio/admin/v3/revoke-tokens/ldap"),
];
