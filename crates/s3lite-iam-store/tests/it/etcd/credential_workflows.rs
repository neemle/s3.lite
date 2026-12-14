use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::{
    IAMStoreSys, INHERITED_POLICY_TYPE, PARENT_CLAIM, TOKEN_REVOKE_TYPE_CLAIM, admin_types, iam_policy_claim_name_sa,
};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use super::store_workflows::initialized_store;
use super::policy_workflows::reports_policy;
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::pkg::policy::{Policy, SESSION_POLICY_NAME};
use s3lite_time::Timestamp;
use serde_json::{Map, json};

pub(super) fn local_iam_sys() -> IAMStoreSys {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    *store.auth.active_cred().write() =
        auth::create_credentials("local-root", "unit-test-signing-key").unwrap();
    store
}

pub(super) async fn add_reader(store: &IAMStoreSys, ctx: &Ctx, name: &str) {
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(ctx, name, request).await.unwrap();
}

pub(super) fn service_credentials(parent: &str) -> auth::Credentials {
    service_credential_with_key("service-key", parent)
}

fn service_credential_with_key(key: &str, parent: &str) -> auth::Credentials {
    let secret = "unit-test-svc-secret";
    let mut claims = Map::from_iter([
        (PARENT_CLAIM.to_string(), json!(parent)),
        (iam_policy_claim_name_sa(), json!(INHERITED_POLICY_TYPE)),
    ]);
    let mut credentials = auth::create_new_credentials_with_metadata(key, secret, &mut claims, secret).unwrap();
    credentials.parent_user = parent.into();
    credentials
}

pub(super) fn session_credentials(store: &IAMStoreSys, key: &str, parent: &str, revoke_type: &str)
    -> auth::Credentials {
    let expiry = Timestamp::now().0.timestamp() + 900;
    let mut claims = Map::from_iter([
        ("exp".into(), json!(expiry)),
        (PARENT_CLAIM.to_string(), json!(parent)),
        (TOKEN_REVOKE_TYPE_CLAIM.to_string(), json!(revoke_type)),
    ]);
    let secret = store.auth.active_cred().read().secret_key.clone();
    let mut credentials =
        auth::create_new_credentials_with_metadata(key, "unit-test-sts-secret", &mut claims, &secret).unwrap();
    credentials.parent_user = parent.into();
    credentials
}

mod service_account_tests;
