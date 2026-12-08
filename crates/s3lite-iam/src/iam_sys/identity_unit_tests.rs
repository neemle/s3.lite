use super::ldap_credential_index::LdapCredentialIndex;
use super::refresh_schedule::RefreshSchedule;
use super::service_account::{add_snapshot_claims, service_account_policy_claims, validate_new_service_account};
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use crate::internal::arn;
use crate::pkg::policy;
use crate::{
    AppState, AuthCtx, EMBEDDED_POLICY_TYPE, IAMObjectStore, IAMStoreSys, INHERITED_POLICY_TYPE,
    PARENT_CLAIM, SESSION_POLICY_NAME_EXTRACTED, iam_policy_claim_name_sa, new_iam_cache,
};
use rand::{SeedableRng, rngs::StdRng};
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use s3lite_types::reloc::iam::IamWatchEvent;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

#[test]
fn a_peer_notification_failure_tags_the_request_with_the_failing_address() {
    use crate::internal::logger::{ReqInfo, request_info, set_req_info};
    use crate::pkg::net::Host;
    use crate::NotificationPeerErr;

    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let peers = [
        NotificationPeerErr {
            host: Host { name: "storage-2.example".into(), ..Default::default() },
            err: Some(anyhow::anyhow!("peer stopped before applying the update")),
        },
        NotificationPeerErr {
            host: Host { name: "storage-3.example".into(), ..Default::default() },
            err: None,
        },
    ];
    log_peer_failures(&ctx, &peers);
    let tags = request_info(&ctx).get_tags_map();
    assert_eq!(tags.get("peerAddress").map(String::as_str), Some("storage-2.example"));
}

fn local_iam() -> IAMSys {
    let app = Box::leak(Box::new(AppState::new()));
    new_iam_sys_with(AuthCtx::of(app))
}

#[test]
fn configured_role_lookup_keeps_the_complete_role_identity() {
    let iam = local_iam();
    let configured = arn::new_iam_role_arn("audit/reader", "us-east-1").unwrap();
    iam.roles_map.write().insert(configured.clone(), "audit-read,inventory".into());
    let queries: &dyn crate::PolicyEntityQueries = &iam;

    let (role, policies) = queries.get_role_policy("arn:s3lite:iam:us-east-1::role/audit/reader").unwrap();
    assert_eq!(role, configured);
    assert_eq!(policies, "audit-read,inventory");

    let missing = "arn:s3lite:iam:us-west-2::role/audit/reader";
    assert_eq!(iam.get_role_policy(missing).unwrap_err().to_string(), format!("RoleARN {missing} is not defined."));
    assert_eq!(iam.get_role_policy("audit/reader").unwrap_err().to_string(), "RoleARN parse err: invalid ARN string format");
}

#[test]
fn the_store_and_first_cache_load_are_separate_readiness_steps() {
    let iam = local_iam();
    assert!(!iam.initialized());
    assert!(!iam.ready_for_decisions());
    let error = iam.initialized_store().err().expect("the store is not attached");
    assert_eq!(error.downcast_ref::<PeerError>(), Some(&PeerError::ServerNotInitialized));

    let store = Arc::new(IAMStoreSys {
        iam_storage_api: Arc::new(IAMObjectStore {
            iam_cache: Arc::new(parking_lot::RwLock::new(new_iam_cache())),
            index: Default::default(),
            obj_api: None,
            slow_load_after: Duration::ZERO,
            users_sys_type: SRV_USERS_SYS_TYPE.get().to_owned(),
            auth: iam.auth,
        }),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth: iam.auth,
    });
    *iam.store.write() = Some(store.clone());
    assert!(iam.initialized());
    assert!(Arc::ptr_eq(&iam.initialized_store().unwrap(), &store));
    assert!(!iam.ready_for_decisions());

    iam.config_loaded.cancel();
    assert!(iam.ready_for_decisions());
}

#[tokio::test]
async fn a_watch_event_outside_the_iam_prefixes_needs_no_store() {
    let iam = local_iam();
    let ctx = Ctx::background();
    for is_created in [false, true] {
        let event = IamWatchEvent { is_created, key_path: "config/settings.json".into() };
        iam.load_watched_event(&ctx, event).await.unwrap();
    }
    assert!(!iam.initialized());
}

#[test]
fn ordinary_service_account_policy_metadata_round_trips_the_normalized_document() {
    let parent = "report-reader";
    let inherited = NewServiceAccountOpts::default();
    let no_policy = validate_new_service_account(parent, &inherited).unwrap();
    assert!(no_policy.is_empty());
    let claims = service_account_policy_claims(parent, &inherited, &no_policy);
    assert_eq!(claims[PARENT_CLAIM], parent);
    assert_eq!(claims[&iam_policy_claim_name_sa()], INHERITED_POLICY_TYPE);
    assert!(!claims.contains_key(policy::SESSION_POLICY_NAME));
    assert_eq!(validate_new_service_account("", &inherited).unwrap_err().downcast_ref::<RequestError>(), Some(&RequestError::InvalidArgument));

    let session_policy = policy::Policy::unmarshal_json(br#"{"Statement": [{
        "Effect": "Allow", "Action": "s3:GetObject", "Resource": "arn:aws:s3:::reports/daily/*"
    }]}"#).unwrap();
    let options = NewServiceAccountOpts { session_policy: Some(session_policy), ..Default::default() };
    let normalized = validate_new_service_account(parent, &options).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&normalized).unwrap()["Version"], policy::DEFAULT_VERSION);
    let claims = service_account_policy_claims(parent, &options, &normalized);
    assert_eq!(claims[&iam_policy_claim_name_sa()], EMBEDDED_POLICY_TYPE);
    assert_eq!(STANDARD.decode(claims[policy::SESSION_POLICY_NAME].as_str().unwrap()).unwrap(), normalized);
    assert!(options.session_policy.unwrap().version.is_empty());
}

#[test]
fn snapshot_metadata_keeps_the_explicit_empty_policy_and_custom_fields() {
    let options = NewServiceAccountOpts {
        preserve_empty_embedded_policy: true,
        session_policy: Some(policy::Policy::default()),
        claims: serde_json::Map::from_iter([
            (policy::SESSION_POLICY_NAME.into(), json!(STANDARD.encode(b"{}"))),
            (SESSION_POLICY_NAME_EXTRACTED.to_string(), json!({})),
            ("team".into(), json!("reports")),
        ]),
        ..Default::default()
    };
    let mut claims = service_account_policy_claims("report-reader", &options, &[]);
    let policy_bytes = STANDARD.decode(claims[policy::SESSION_POLICY_NAME].as_str().unwrap()).unwrap();
    let policy: policy::Policy = serde_json::from_slice(&policy_bytes).unwrap();
    assert_eq!(policy.version, policy::DEFAULT_VERSION);
    assert!(policy.statements.is_empty());
    assert_eq!(claims[&iam_policy_claim_name_sa()], EMBEDDED_POLICY_TYPE);

    add_snapshot_claims(&mut claims, &options);
    assert_eq!(claims["team"], "reports");
    assert!(!claims.contains_key(SESSION_POLICY_NAME_EXTRACTED.as_str()));
    assert_eq!(STANDARD.decode(claims[policy::SESSION_POLICY_NAME].as_str().unwrap()).unwrap(), policy_bytes);

    let legacy = NewServiceAccountOpts { session_policy: None, ..options };
    let claims = service_account_policy_claims("report-reader", &legacy, &[]);
    assert_eq!(claims[policy::SESSION_POLICY_NAME], STANDARD.encode(b"{}"));
    assert_eq!(claims[&iam_policy_claim_name_sa()], EMBEDDED_POLICY_TYPE);
}

#[test]
fn seeded_refresh_delays_stay_within_the_configured_window() {
    let base_interval = Duration::from_secs(18);
    let mut schedule = RefreshSchedule { rng: StdRng::seed_from_u64(731), base_interval };
    let delays: Vec<_> = (0..16).map(|_| schedule.next_wait()).collect();
    assert!(delays.iter().all(|delay| (Duration::from_secs(9)..Duration::from_secs(27)).contains(delay)));
    assert!(delays.windows(2).any(|pair| pair[0] != pair[1]));

    schedule.base_interval = Duration::ZERO;
    assert_eq!(schedule.next_wait(), Duration::ZERO);
}

#[test]
fn the_ldap_index_keeps_directory_spelling_and_normalized_parent_separate() {
    let mut index = LdapCredentialIndex::default();
    let first = "UID=Alex,OU=Reports,DC=Example";
    let second = "UID=Sam,OU=Reports,DC=Example";
    index.register_user("uid=alex,ou=reports,dc=example", "alex".into(), first.into());
    index.register_user("uid=sam,ou=reports,dc=example", "sam".into(), second.into());

    assert_eq!(index.actual_dns, [first, second]);
    assert_eq!(index.username_by_actual_dn[first], "alex");
    assert_eq!(index.username_by_actual_dn[second], "sam");
    assert_eq!(index.parent_by_actual_dn[first], "uid=alex,ou=reports,dc=example");
    assert_eq!(index.parent_by_actual_dn[second], "uid=sam,ou=reports,dc=example");
    assert!(index.credentials_by_parent.is_empty());
}

fn attach_in_memory_identity_cache(iam: &IAMSys) -> Arc<parking_lot::RwLock<s3lite_ports::cmd::iam_cache::IamCache>> {
    let cache = Arc::new(parking_lot::RwLock::new(new_iam_cache()));
    let store = IAMStoreSys {
        iam_storage_api: Arc::new(IAMObjectStore {
            iam_cache: cache.clone(),
            index: Default::default(),
            obj_api: None,
            slow_load_after: Duration::ZERO,
            users_sys_type: SRV_USERS_SYS_TYPE.get().to_owned(),
            auth: iam.auth,
        }),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth: iam.auth,
    };
    *iam.store.write() = Some(Arc::new(store));
    cache
}

#[tokio::test]
async fn identity_requests_wait_for_initial_cache_load_and_respect_request_cancellation() {
    let iam = local_iam();
    let ctx = Ctx::background().child();
    let (_, found) = iam.check_key(&ctx, "report-reader").await.unwrap();
    assert!(!found);
    let error = iam.list_users(&ctx).await.unwrap_err();
    assert_eq!(error.downcast_ref::<PeerError>(), Some(&PeerError::ServerNotInitialized));

    let _cache = attach_in_memory_identity_cache(&iam);
    let canceled = ctx.child();
    canceled.cancel();
    let error = iam.list_users(&canceled).await.unwrap_err();
    assert_eq!(error.downcast_ref::<s3lite_ctx::CtxError>(), Some(&s3lite_ctx::CtxError::Canceled));
    assert!(!iam.ready_for_decisions());

    iam.config_loaded.cancel();
    assert!(iam.list_users(&ctx).await.unwrap().is_empty());
    assert!(iam.list_bucket_users(&ctx, "reports").await.unwrap().is_empty());
    let error = iam.list_ldap_users(&ctx).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::IamError::IAMActionNotAllowed));
}

#[tokio::test]
async fn key_lookup_distinguishes_root_enabled_and_disabled_credentials_in_the_loaded_cache() {
    use crate::internal::auth::{ACCOUNT_OFF, create_credentials};
    use s3lite_iam_store::AuthPorts;
    use s3lite_types::reloc::iam::new_user_identity;

    let iam = local_iam();
    let cache = attach_in_memory_identity_cache(&iam);
    let root = create_credentials("test-root", "root-signing-material").unwrap();
    *iam.auth.active_cred().write() = root.clone();
    let enabled = create_credentials("report-reader", "reader-test-secret").unwrap();
    let mut disabled = create_credentials("former-reader", "former-test-secret").unwrap();
    disabled.status = ACCOUNT_OFF.into();
    cache.write().iam_users_map.extend([
        (enabled.access_key.clone(), new_user_identity(enabled.clone())),
        (disabled.access_key.clone(), new_user_identity(disabled.clone())),
    ]);
    iam.config_loaded.cancel();
    let ctx = Ctx::background();

    for (expected, valid) in [(root, true), (enabled, true), (disabled, false)] {
        let (identity, authorized) = iam.get_user(&ctx, &expected.access_key).await;
        assert_eq!(identity.credentials.access_key, expected.access_key);
        assert_eq!(authorized, valid);
    }
    let users = iam.list_users(&ctx).await.unwrap();
    assert_eq!(users.len(), 2);
    assert!(users.contains_key("report-reader"));
    assert!(users.contains_key("former-reader"));
}

#[tokio::test]
async fn cached_policy_controls_regular_users_and_explicit_denials() {
    use crate::internal::auth::create_credentials;
    use s3lite_types::reloc::iam::{PolicyDoc, new_mapped_policy, new_user_identity};

    let iam = local_iam();
    let cache = attach_in_memory_identity_cache(&iam);
    let reader = create_credentials("report-reader", "reader-test-secret").unwrap();
    let document = policy::Policy::unmarshal_json(br#"{"Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/private/*"}
    ]}"#).unwrap();
    {
        let mut cache = cache.write();
        cache.iam_users_map.insert(reader.access_key.clone(), new_user_identity(reader));
        cache.iam_user_policy_map.insert("report-reader".into(), new_mapped_policy("reports-read"));
        cache.iam_policy_docs_map.insert("reports-read".into(), PolicyDoc { policy: document, ..Default::default() });
    }
    iam.config_loaded.cancel();
    assert_eq!(iam.current_policies("reports-read").await.unwrap(), "reports-read");

    let daily = policy::Args {
        account_name: "report-reader".into(),
        action: policy::GET_OBJECT_ACTION,
        bucket_name: "reports".into(),
        object_name: "daily/report.csv".into(),
        ..Default::default()
    };
    assert!(iam.is_allowed(daily.clone()).await);
    let private = policy::Args { object_name: "private/report.csv".into(), ..daily.clone() };
    assert!(!iam.is_allowed(private).await);
    let unknown = policy::Args { account_name: "unknown-reader".into(), ..daily.clone() };
    assert!(!iam.is_allowed(unknown).await);
    let owner = policy::Args { is_owner: true, object_name: "private/report.csv".into(), ..daily };
    assert!(iam.is_allowed(owner).await);
}

#[tokio::test]
async fn an_inherited_service_account_requires_the_parent_from_its_identity_record() {
    use crate::internal::auth::create_credentials;
    use s3lite_iam_store::AuthPorts;

    let iam = local_iam();
    let root = create_credentials("test-root", "root-signing-material").unwrap();
    *iam.auth.active_cred().write() = root.clone();
    let claims = service_account_policy_claims(&root.access_key, &NewServiceAccountOpts::default(), &[]);
    let args = policy::Args {
        account_name: "report-service".into(),
        action: policy::GET_OBJECT_ACTION,
        bucket_name: "reports".into(),
        object_name: "daily/report.csv".into(),
        claims: claims.into_iter().collect(),
        ..Default::default()
    };
    assert!(iam.is_allowed_service_account(args.clone(), &root.access_key).await);
    assert!(!iam.is_allowed_service_account(args, "former-parent").await);
}

#[tokio::test]
async fn an_sts_role_uses_its_mapped_policy_instead_of_the_parent_users_policy() {
    use s3lite_types::reloc::iam::PolicyDoc;

    let iam = local_iam();
    let cache = attach_in_memory_identity_cache(&iam);
    let role = arn::new_iam_role_arn("audit/reader", "us-east-1").unwrap();
    iam.roles_map.write().insert(role.clone(), "audit-read".into());
    let document = policy::Policy::unmarshal_json(br#"{"Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::audit/daily/*"}
    ]}"#).unwrap();
    cache.write().iam_policy_docs_map.insert("audit-read".into(), PolicyDoc { policy: document, ..Default::default() });
    let read = policy::Args {
        account_name: "audit-session".into(),
        action: policy::GET_OBJECT_ACTION,
        bucket_name: "audit".into(),
        object_name: "daily/report.csv".into(),
        claims: std::collections::HashMap::from([("roleArn".into(), json!(role.to_string()))]),
        ..Default::default()
    };
    assert!(iam.is_allowed_sts(read.clone(), "audit-user").await);
    let outside_role = policy::Args { object_name: "private/report.csv".into(), ..read.clone() };
    assert!(!iam.is_allowed_sts(outside_role, "audit-user").await);
    let mut outside_region = read;
    outside_region.claims.insert("roleArn".into(), json!("arn:s3lite:iam:us-west-2::role/audit/reader"));
    assert!(!iam.is_allowed_sts(outside_region, "audit-user").await);
}
