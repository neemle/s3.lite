use super::*;
use crate::iam_sys::service_account::new_iam_sys_with;
use parking_lot::RwLock;
use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_types::reloc::iam::new_user_identity;
use std::time::Duration;

#[tokio::test]
async fn a_regular_key_is_not_a_derived_account_when_read_from_cache() {
    let ctx = Ctx::background();
    let app = Box::leak(Box::new(AppState::new()));
    let iam = new_iam_sys_with(AuthCtx::of(app));
    let mut cache = new_iam_cache();
    let key = "report-reader";
    let credentials = auth::create_credentials(key, "unit-reader-secret").unwrap();
    cache.iam_users_map.insert(key.into(), new_user_identity(credentials));
    let storage = IAMObjectStore {
        iam_cache: Arc::new(RwLock::new(cache)),
        index: Arc::new(IamRevisionIndex::default()),
        users_sys_type: SRV_USERS_SYS_TYPE.get().to_owned(),
        obj_api: None,
        slow_load_after: Duration::ZERO,
        auth: iam.auth,
    };
    *iam.store.write() = Some(Arc::new(IAMStoreSys {
        iam_storage_api: Arc::new(storage),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth: iam.auth,
    }));

    let temporary = iam.get_temp_account(&ctx, key).await.err().unwrap();
    let service = iam.get_service_account_identity(&ctx, key).await.err().unwrap();
    assert!(
        s3lite_errkit::has(&temporary, &IamError::NoSuchTempAccount) && s3lite_errkit::has(&service, &IamError::NoSuchServiceAccount),
        "temporary account: {temporary:#}, service account: {service:#}",
    );
    assert!(iam.store().get_user(key).1);
}

// The same cache, filled with the identities a peer would have loaded for these keys.
fn iam_holding(identities: impl IntoIterator<Item = UserIdentity>) -> IAMSys {
    let app = Box::leak(Box::new(AppState::new()));
    let iam = new_iam_sys_with(AuthCtx::of(app));
    let mut cache = new_iam_cache();
    for identity in identities {
        cache.iam_users_map.insert(identity.credentials.access_key.clone(), identity);
    }
    let storage = IAMObjectStore {
        iam_cache: Arc::new(RwLock::new(cache)),
        index: Arc::new(IamRevisionIndex::default()),
        users_sys_type: SRV_USERS_SYS_TYPE.get().to_owned(),
        obj_api: None,
        slow_load_after: Duration::ZERO,
        auth: iam.auth,
    };
    *iam.store.write() = Some(Arc::new(IAMStoreSys {
        iam_storage_api: Arc::new(storage),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth: iam.auth,
    }));
    iam
}

#[tokio::test]
async fn a_temporary_key_whose_embedded_policy_cannot_be_parsed_is_never_read_as_an_unrestricted_one() {
    let ctx = Ctx::background();
    let mut claims = serde_json::Map::from_iter([
        (policy::SESSION_POLICY_NAME.to_owned(), serde_json::json!("bm90IGEgcG9saWN5")),
        ("exp".to_owned(), serde_json::json!(Timestamp::now().unix() + 900)),
    ]);
    let credentials = auth::create_new_credentials_with_metadata(
        "report-session", "unit-report-session-key", &mut claims, "unit-report-session-key",
    ).unwrap();
    assert!(credentials.is_temp(), "a signed session token with an expiry is a temporary key");
    let iam = iam_holding([new_user_identity(credentials)]);

    let error = iam.get_temp_account(&ctx, "report-session").await.err().unwrap();
    let unreadable = policy::parse_config(&mut std::io::Cursor::new(b"not a policy".to_vec())).unwrap_err();
    assert_eq!(error.root_cause().to_string(), unreadable.root_cause().to_string(), "the token is read, then its policy is refused: {error:#}");
}

#[tokio::test]
async fn an_account_whose_session_token_cannot_be_verified_is_not_reported_as_having_no_claims() {
    let ctx = Ctx::background();
    let mut credentials = auth::create_credentials("unreadable-session", "unit-unreadable-session-key").unwrap();
    credentials.session_token = "not-a-token".to_owned();
    let iam = iam_holding([new_user_identity(credentials)]);

    let error = iam.get_account_with_claims(&ctx, "unreadable-session").await.err().unwrap();
    assert!(!s3lite_errkit::has(&error, &IamError::NoSuchAccount), "the key is known; only the claims of its token are unreadable: {error:#}");
}
