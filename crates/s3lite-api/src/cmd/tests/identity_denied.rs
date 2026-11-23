//! Every identity call of the admin API refuses a caller that no policy covers, one that signs with a wrong secret and one that
//! the server does not know: none of them reaches what the call does.
use crate::cmd::peer_rest_server::reply;
use crate::cmd::tests::identity_world::{READ_POLICY, Who, send_as, start_with_users};
use s3lite_services::cmd::PoolDecommissionControl;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;

/// A method, a path and a body of every identity call: the users, the groups, the policies, the service accounts and access
/// keys, the LDAP and OpenID calls, the identity provider configs, and the export and import of the IAM.
const CALLS: &[(&str, &str, &str)] = &[
    ("GET", "/api/v1/account", ""),
    ("GET", "/api/v1/users?bucket=photos", ""),
    ("GET", "/api/v1/users", ""),
    ("GET", "/api/v1/users/alice", ""),
    ("PUT", "/api/v1/users/zed", r#"{"secretKey":"zed-secret-123","status":"enabled"}"#),
    ("DELETE", "/api/v1/users/alice", ""),
    ("PUT", "/api/v1/users/alice/status?status=disabled", ""),
    ("GET", "/api/v1/groups", ""),
    ("GET", "/api/v1/groups/devs", ""),
    ("PUT", "/api/v1/groups/devs/members", r#"{"members":["alice"]}"#),
    ("PUT", "/api/v1/groups/devs/status?status=disabled", ""),
    ("GET", "/api/v1/policies", ""),
    ("GET", "/api/v1/policies?bucket=photos", ""),
    ("GET", "/api/v1/policies/readonly", ""),
    ("PUT", "/api/v1/policies/zzz", READ_POLICY),
    ("DELETE", "/api/v1/policies/readonly", ""),
    ("GET", "/api/v1/policy-mappings", ""),
    ("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=alice&isGroup=false", ""),
    ("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["readonly"],"user":"alice"}"#),
    ("GET", "/api/v1/temporary-accounts/nokey", ""),
    ("PUT", "/api/v1/service-accounts", "{}"),
    ("GET", "/api/v1/service-accounts", ""),
    ("GET", "/api/v1/service-accounts/nokey", ""),
    ("POST", "/api/v1/service-accounts/nokey", r#"{"newName":"x"}"#),
    ("DELETE", "/api/v1/service-accounts/nokey", ""),
    ("GET", "/api/v1/access-keys/nokey", ""),
    ("GET", "/api/v1/access-keys?listType=all", ""),
    ("DELETE", "/api/v1/tokens/builtin?user=alice&fullRevoke=true", ""),
    ("GET", "/api/v1/ldap/policy-mappings", ""),
    ("POST", "/api/v1/ldap/policy-mappings/attach", r#"{"policies":["readonly"],"user":"alice"}"#),
    ("PUT", "/api/v1/ldap/service-accounts", "{}"),
    ("GET", "/api/v1/ldap/access-keys?userDN=alice", ""),
    ("GET", "/api/v1/ldap/access-keys?listType=all&all=true", ""),
    ("GET", "/api/v1/openid/access-keys?listType=all&allConfigs=true&all=true", ""),
    ("GET", "/api/v1/identity-providers/openid", ""),
    ("GET", "/api/v1/identity-providers/openid/dex1", ""),
    ("PUT", "/api/v1/identity-providers/openid/dex1", "client_id=a"),
    ("POST", "/api/v1/identity-providers/openid/dex1", "client_id=a"),
    ("DELETE", "/api/v1/identity-providers/openid/dex1", ""),
    ("GET", "/api/v1/iam/export", ""),
    ("PUT", "/api/v1/iam/import", "not a zip"),
];

/// What a user without a policy gets: the own account and the own keys are theirs, and an account that does not exist is
/// told before the right to see it is asked for.
fn status_of_a_user_without_a_policy(method: &str, path: &str) -> u16 {
    match (method, path) {
        ("GET", "/api/v1/account" | "/api/v1/service-accounts" | "/api/v1/access-keys?listType=all") => 200,
        (_, "/api/v1/service-accounts/nokey") => 404,
        _ => 403,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_identity_call_is_served_to_a_caller_without_a_policy_with_a_wrong_secret_or_unknown() {
    let server = start_with_users("identity-denied").await;
    let callers = [
        ("a user without a policy", Who::user("bob")),
        ("a user with a wrong secret", Who { secret_key: "not-the-secret-12".to_string(), ..Who::user("alice") }),
        ("an unknown user", Who { access_key: "nobody-here".to_string(), secret_key: "whatever-secret-1".to_string(), session_token: String::new() }),
    ];
    let mut served = Vec::new();
    for (what, who) in &callers {
        for (method, path, body) in CALLS {
            let reply = send_as(&server, who, method, path, body).await;
            let expected_status = if who.access_key == "bob" { status_of_a_user_without_a_policy(method, path) } else { 403 };
            if reply.status != expected_status {
                served.push(format!("{what}: {method} {path}: {} {:.100}", reply.status, reply.text()));
            }
        }
    }
    assert!(served.is_empty(), "{}", served.join("\n"));
}
