//! The helpers of the identity handlers that decide for a credential: whether it carries a session policy, whether it may manage
//! the credentials of the root user, whether an expiration is acceptable, and what a self-service action of a plain user is checked
//! against.
use super::identity_world::READ_POLICY;
use super::server::TestServer;
use crate::cmd::admin_handlers_users::{
    add_expiration_to_cond_values, can_manage_root_credentials, has_active_session_policy,
    is_allowed_service_account_action,
};
use s3lite_services::cmd::{
    AuthPorts, INHERITED_POLICY_TYPE, SESSION_POLICY_NAME_EXTRACTED, SITE_REPLICATOR_SVC_ACC,
    account, iam_policy_claim_name_sa, service,
};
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
use crate::internal::auth;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use serde_json::json;
use std::collections::HashMap;

/// The decoded session policy that the claims of a credential carry for the authorization.
fn session_policy_claim() -> (String, serde_json::Value) {
    (SESSION_POLICY_NAME_EXTRACTED.clone(), json!(READ_POLICY))
}

fn credential(access_key: &str, parent_user: &str, expires: bool, claims: Vec<(String, serde_json::Value)>) -> auth::Credentials {
    auth::Credentials {
        access_key: access_key.to_string(),
        parent_user: parent_user.to_string(),
        session_token: "token".to_string(),
        expiration: if expires { Timestamp::now() } else { Timestamp::default() },
        claims: claims.into_iter().collect::<HashMap<_, _>>(),
        ..Default::default()
    }
}

fn service_claims(policy_type: &str, with_session_policy: bool) -> Vec<(String, serde_json::Value)> {
    let mut claims = vec![(iam_policy_claim_name_sa(), json!(policy_type))];
    claims.extend(with_session_policy.then(session_policy_claim));
    claims
}

#[test]
fn a_credential_carries_an_active_session_policy_when_it_is_temporary_or_a_service_account_with_one() {
    let temporary = |claims| credential("temp", "alice", true, claims);
    let service = |claims| credential("service", "alice", false, claims);
    for (what, cred, expected) in [
        ("a temporary credential with a session policy", temporary(vec![session_policy_claim()]), true),
        ("a temporary credential without one", temporary(Vec::new()), false),
        ("a service account that inherits the policy of the user", service(service_claims(INHERITED_POLICY_TYPE, false)), false),
        ("a service account with a policy of its own", service(service_claims("embedded-policy", true)), true),
        ("a service account with an embedded policy that says nothing", service(service_claims("embedded-policy", false)), false),
        ("a user", credential("alice", "", false, Vec::new()), false),
    ] {
        assert_eq!(has_active_session_policy(&cred), expected, "{what}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_root_user_and_its_unrestricted_accounts_manage_the_credentials_of_the_root_user() {
    let server = TestServer::start("units-root-credentials").await;
    let root = server.app.iam.active_cred.read().access_key.clone();
    let service = |access_key: &str, parent: &str, claims| credential(access_key, parent, false, claims);
    for (what, cred, expected) in [
        ("the root user", credential(&root, "", false, Vec::new()), true),
        ("an account of the root user that inherits", service("inherits", &root, service_claims(INHERITED_POLICY_TYPE, false)), true),
        ("an account of the root user with a session policy", service("narrowed", &root, service_claims("embedded-policy", true)), false),
        ("the account of the site replication", service(SITE_REPLICATOR_SVC_ACC, &root, service_claims(INHERITED_POLICY_TYPE, false)), false),
        ("an account of another user", service("inherits", "alice", service_claims(INHERITED_POLICY_TYPE, false)), false),
    ] {
        assert_eq!(can_manage_root_credentials(&server.app.iam, &cred), expected, "{what}");
    }
}

#[test]
fn an_expiration_is_acceptable_when_it_is_absent_unlimited_or_to_come() {
    let mut values = HashMap::new();
    for absent in [None, Some(Timestamp::default()), Some(Timestamp::epoch())] {
        assert!(add_expiration_to_cond_values(&absent, &mut values).is_ok());
        assert!(values.is_empty(), "no duration for {absent:?}");
    }
    let past = Timestamp(*Timestamp::now() - chrono::Duration::seconds(60));
    let error = add_expiration_to_cond_values(&Some(past), &mut values).unwrap_err();
    assert_eq!(error.to_string(), "unsupported expiration time");
    let to_come = Timestamp(*Timestamp::now() + chrono::Duration::seconds(3600));
    add_expiration_to_cond_values(&Some(to_come), &mut values).unwrap();
    let seconds: i64 = values["DurationSeconds"][0].parse().unwrap();
    assert!((3590..=3600).contains(&seconds), "{seconds}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plain_user_acts_on_the_own_account_unless_a_policy_denies_it_and_a_user_that_cannot_be_read_does_not() {
    let server = TestServer::start("units-self-service").await;
    let user = credential("nobody-here", "", false, Vec::new());
    let args = |account: &str| policy::Args { account_name: account.to_string(), action: policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION.into(), deny_only: true, ..Default::default() };
    assert!(!is_allowed_service_account_action(&server.app.iam, &user, args("")).await, "the policies of no name cannot be read");
    assert!(is_allowed_service_account_action(&server.app.iam, &user, args("nobody-here")).await, "a user without a policy is stopped by an explicit deny only");
}
