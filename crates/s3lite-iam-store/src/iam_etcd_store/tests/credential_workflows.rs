use super::*;
use super::store_workflows::initialized_store;
use super::policy_workflows::reports_policy;
use crate::internal::auth;
use crate::pkg::policy::{Policy, SESSION_POLICY_NAME};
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

#[tokio::test]
async fn rotating_a_service_key_persists_the_change_and_listing_hides_both_secrets() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let credentials = service_credentials("reader");
    store.add_service_account(&ctx, credentials.clone()).await.unwrap();
    let duplicate = store.add_service_account(&ctx, credentials).await.unwrap_err();
    assert!(duplicate.to_string().contains("already taken"));

    let rotated = UpdateServiceAccountOpts {
        parent_user: "reader".into(),
        secret_key: "unit-test-rotated-key".into(),
        name: "audit-client".into(),
        description: "reads audit reports".into(),
        status: admin_types::ACCOUNT_DISABLED.to_string(),
        ..Default::default()
    };
    store.update_service_account(&ctx, "service-key", rotated).await.unwrap();
    assert_eq!(
        store.load_secret_key(&ctx, "service-key", SVC_USER).await.unwrap(),
        "unit-test-rotated-key",
    );
    let listed = store.list_service_accounts(&ctx, "reader").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "audit-client");
    assert_eq!(listed[0].status, auth::ACCOUNT_OFF);
    assert!(listed[0].secret_key.is_empty() && listed[0].session_token.is_empty());
    assert!(store.list_service_accounts(&ctx, "other-reader").await.unwrap().is_empty());
}

#[tokio::test]
async fn the_regular_user_admin_endpoints_refuse_to_replace_a_service_account() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let credentials = service_credentials("reader");
    let key = credentials.access_key.clone();
    store.add_service_account(&ctx, credentials.clone()).await.unwrap();

    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "regular-user-replacement".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    let refusal = store.add_user(&ctx, &key, request).await.unwrap_err();
    assert!(s3lite_errkit::has(&refusal, &IamError::IAMActionNotAllowed));
    let hidden = store.get_user_info(&key).await.err().unwrap();
    assert!(s3lite_errkit::has(&hidden, &IamError::IAMActionNotAllowed));
    let error = store.set_user_status(&ctx, &key, admin_types::ACCOUNT_DISABLED).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
    assert_eq!(store.load_secret_key(&ctx, &key, SVC_USER).await.unwrap(), credentials.secret_key);
    let error = store.load_secret_key(&ctx, &key, REG_USER).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
}

#[tokio::test]
async fn service_account_creation_preserves_live_keys_and_disallows_service_account_parents() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let token_key = "console-token";
    let token = session_credentials(&store, token_key, "reader", "console");
    store.set_temp_user(&ctx, token_key, token, "").await.unwrap();

    for (key, parent, reason) in [
        ("reader", "reader", "taken by another user"),
        (token_key, "reader", "taken by a temporary credential"),
        ("nested-service", "service-key", "for another service account"),
    ] {
        let credentials = service_credential_with_key(key, parent);
        let error = store.add_service_account(&ctx, credentials).await.unwrap_err();
        assert!(error.to_string().contains(reason), "{error:#}");
        let absent = store.load_secret_key(&ctx, key, SVC_USER).await.unwrap_err();
        assert!(s3lite_errkit::has(&absent, &IamError::NoSuchUser));
    }
    assert!(store.get_user("reader").1);
    assert!(store.get_user(token_key).1);
    assert!(store.get_user("service-key").1);
}

#[tokio::test]
async fn an_edit_for_a_previous_parent_leaves_the_service_account_unchanged() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let edit = UpdateServiceAccountOpts {
        parent_user: "former-parent".into(),
        secret_key: "unit-test-rejected-rotation".into(),
        ..Default::default()
    };
    let error = store.update_service_account(&ctx, "service-key", edit).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchServiceAccount));
    assert_eq!(
        store.load_secret_key(&ctx, "service-key", SVC_USER).await.unwrap(),
        "unit-test-svc-secret",
    );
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

#[tokio::test]
async fn a_stale_peer_cannot_replace_a_live_service_key_and_can_recreate_it_after_deletion() {
    let (writer, peer) = super::cache_notifications::peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    add_reader(&writer, &ctx, "next-owner").await;
    writer.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    assert!(!peer.get_user("service-key").1);

    let replacement = service_credentials("next-owner");
    let refusal = peer.add_service_account(&ctx, replacement.clone()).await.unwrap_err();
    assert!(refusal.to_string().contains("already exists in storage"));
    assert_eq!(writer.get_user("service-key").0.credentials.parent_user, "reader");

    writer.delete_user(&ctx, "service-key", SVC_USER).await.unwrap();
    peer.add_service_account(&ctx, replacement).await.unwrap();
    let (fresh, found) = peer.get_user("service-key");
    assert!(found);
    assert_eq!(fresh.credentials.parent_user, "next-owner");
    assert!(!fresh.revoked_before.is_zero());
}

#[tokio::test]
async fn revoking_one_token_kind_keeps_other_tokens_for_the_same_user() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    add_reader(&store, &ctx, "other-reader").await;
    for (key, parent, kind) in [
        ("report-job-key", "reader", "report-job"),
        ("console-key", "reader", "console"),
        ("other-report-key", "other-reader", "report-job"),
    ] {
        store.set_temp_user(&ctx, key, session_credentials(&store, key, parent, kind), "").await.unwrap();
    }
    let all = store.list_access_keys(&ctx).await.unwrap();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|cred| cred.secret_key.is_empty() && cred.session_token.is_empty()));
    let (revoked, error) = store.revoke_tokens(&ctx, "reader", "report-job").await;
    assert!(error.is_none(), "every token of the requested type was revoked: {error:?}");
    assert_eq!(revoked, ["report-job-key"]);
    assert!(store.revision_index().get(&get_user_identity_path("report-job-key", STS_USER)).deleted);
    let remaining = store.list_sts_accounts(&ctx, "reader").await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].access_key, "console-key");
    assert!(remaining[0].session_token.is_empty());
    assert_eq!(store.list_sts_accounts(&ctx, "other-reader").await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_directory_group_refresh_preserves_a_secret_rotated_since_the_lookup() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let parent = "uid=auditor,dc=example";
    store.add_service_account(&ctx, service_credentials(parent)).await.unwrap();
    let (before, found) = store.get_user("service-key");
    assert!(found);
    let original = before.credentials;
    assert!(!store.refresh_user_groups(&ctx, original.clone(), Vec::new()).await.unwrap());

    let rotate = UpdateServiceAccountOpts {
        parent_user: parent.into(),
        secret_key: "unit-test-rotated-key".into(),
        ..Default::default()
    };
    store.update_service_account(&ctx, "service-key", rotate).await.unwrap();
    let groups = vec!["cn=audit,ou=teams,dc=example".into()];
    assert!(store.refresh_user_groups(&ctx, original, groups.clone()).await.unwrap());
    let (updated, found) = store.get_user("service-key");
    assert!(found);
    assert_eq!(updated.credentials.groups, groups);
    assert_eq!(updated.credentials.parent_user, parent);
    assert_eq!(updated.credentials.secret_key, "unit-test-rotated-key");
}

#[tokio::test]
async fn a_failed_sts_group_refresh_keeps_the_previous_groups_visible_until_retry() {
    let (mut backend, transport) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let store = initialized_store(backend);
    *store.auth.active_cred().write() = auth::create_credentials("local-root", "unit-test-signing-key").unwrap();
    let ctx = Ctx::background();
    let key = "directory-session";
    let parent = "uid=auditor,dc=example";
    let mut credentials = session_credentials(&store, key, parent, "console");
    let previous = vec!["cn=former-team,dc=example".into()];
    credentials.groups = previous.clone();
    store.set_temp_user(&ctx, key, credentials.clone(), "").await.unwrap();
    let path = get_user_identity_path(key, STS_USER);
    *transport.write_failure.lock().unwrap() = Some((
        format!("tenant/{path}").into_bytes(), std::io::ErrorKind::ConnectionReset,
    ));
    let groups = vec!["cn=security-audit,dc=example".into()];
    let error = store.refresh_user_groups(&ctx, credentials.clone(), groups.clone()).await.unwrap_err();
    assert!(error.to_string().contains("connection reset"));
    assert_eq!(store.get_user(key).0.credentials.groups, previous);
    assert!(store.refresh_user_groups(&ctx, credentials.clone(), groups.clone()).await.unwrap());
    let mut reloaded = HashMap::new();
    store.load_user(&ctx, key, STS_USER, &mut reloaded).await.unwrap();
    assert_eq!(reloaded[key].credentials.groups, groups);
    assert_eq!(reloaded[key].credentials.session_token, credentials.session_token);
}

#[tokio::test]
async fn a_retried_service_account_snapshot_refreshes_the_peer_without_rewriting_storage() {
    let (backend, transport) = local_etcd();
    let peer_backend = new_iam_etcd_store(
        backend.client.clone(), backend.users_sys_type.clone(), backend.auth,
    );
    let writer = initialized_store(backend);
    let peer = initialized_store(peer_backend);
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    let stamp = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let replicated = with_iam_replication_time(&ctx, stamp.clone());
    let credentials = service_credentials("reader");
    writer.add_service_account(&replicated, credentials.clone()).await.unwrap();
    let writes = transport.writes.load(Ordering::Relaxed);
    assert!(!peer.get_user("service-key").1);

    assert_eq!(peer.add_service_account(&replicated, credentials).await.unwrap(), stamp);
    assert_eq!(transport.writes.load(Ordering::Relaxed), writes);
    let (cached, found) = peer.get_user("service-key");
    assert!(found);
    assert_eq!(cached.credentials.parent_user, "reader");
    assert!(cached.credentials.is_implied_policy());
}

#[tokio::test]
async fn editing_the_session_policy_can_narrow_a_service_account_and_restore_inheritance() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let expiration = Timestamp::now() + std::time::Duration::from_secs(1_800);
    let restricted = UpdateServiceAccountOpts {
        expiration: Some(expiration.clone()),
        session_policy: Some(reports_policy()),
        ..Default::default()
    };
    store.update_service_account(&ctx, "service-key", restricted).await.unwrap();
    let (record, found) = store.get_user("service-key");
    assert!(found);
    assert_eq!(record.credentials.expiration, expiration);
    assert_eq!(record.credentials.claims[&iam_policy_claim_name_sa()], EMBEDDED_POLICY_TYPE);
    assert!(record.credentials.claims.contains_key(SESSION_POLICY_NAME));

    let inherit = UpdateServiceAccountOpts { session_policy: Some(Policy::default()), ..Default::default() };
    store.update_service_account(&ctx, "service-key", inherit).await.unwrap();
    let (record, found) = store.get_user("service-key");
    assert!(found && record.credentials.is_implied_policy());
    assert!(!record.credentials.claims.contains_key(SESSION_POLICY_NAME));
}

#[test]
fn an_expired_peer_snapshot_keeps_its_expiration_while_local_issuance_enforces_the_window() {
    use std::time::Duration;

    let ctx = Ctx::background();
    let now = Timestamp::now();
    let too_soon = now.clone() + Duration::from_secs(60);
    let too_late = now.clone() + Duration::from_secs(366 * 24 * 3_600);
    assert!(validate_svc_expiration_in_utc(&ctx, too_soon).is_err());
    assert!(validate_svc_expiration_in_utc(&ctx, too_late).is_err());
    validate_svc_expiration_in_utc(&ctx, now + Duration::from_secs(1_800)).unwrap();
    validate_svc_expiration_in_utc(&ctx, TIME_SENTINEL.clone()).unwrap();

    let expired = Timestamp::from_secs_nanos(1_700_000_000, 0);
    assert!(validate_svc_expiration_in_utc(&ctx, expired.clone()).is_err());
    let peer = with_iam_replication_time(&ctx, expired.clone());
    validate_svc_expiration_in_utc(&peer, expired).unwrap();
}
