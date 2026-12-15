use s3lite_types::reloc::iam::{
    IamRevision, REG_USER, STS_USER, UserIdentity, get_user_identity_path, new_user_identity,
};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::admin_types;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::IamError;

// An identity that is not a plain account is only usable while its parent is
// alive and enabled.

fn temp_child(access_key: &str, parent_user: &str) -> auth::Credentials {
    let mut credentials = auth::Credentials::default();
    credentials.access_key = access_key.to_string();
    credentials.parent_user = parent_user.to_string();
    credentials.session_token = "unit-test-session-token".to_string();
    credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
    credentials
}

#[tokio::test]
async fn a_deleted_temporary_identity_that_has_not_expired_is_only_reported_absent() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let key = "AKIASTSKEY0000000002";
    let path = get_user_identity_path(key, STS_USER);
    let mut identity = new_user_identity(temp_child(key, "reader"));
    identity.deleted = true;
    identity.expires_at = Timestamp::now() + std::time::Duration::from_secs(3600);
    objects.insert(&path, serde_json::to_vec(&identity).unwrap(), Timestamp::now());

    let (loaded, error) = storage.load_user_identity(&ctx, key, STS_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser));
    assert!(loaded.credentials.access_key.is_empty());

    // Reclamation waits for the token to be past its expiry: the record is intact.
    let stored: UserIdentity = serde_json::from_slice(&objects.record(&path).unwrap()).unwrap();
    assert!(stored.deleted);
    assert_eq!(stored.expires_at, identity.expires_at);
}

#[tokio::test]
async fn a_temporary_credential_of_a_disabled_parent_is_denied() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let mut parent = auth::Credentials::default();
    parent.access_key = "parent".to_string();
    parent.status = auth::ACCOUNT_OFF.to_string();
    {
        let mut cache = store.lock().await;
        cache.iam_users_map.insert("parent".to_string(), new_user_identity(parent));
        cache.iam_users_map.insert("child".to_string(), new_user_identity(temp_child("child", "parent")));
    }

    let (identity, found) = store.get_user("child");
    assert!(!found);
    assert!(identity.credentials.access_key.is_empty());
}

#[tokio::test]
async fn a_temporary_credential_of_an_enabled_parent_is_kept() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let mut parent = auth::Credentials::default();
    parent.access_key = "parent".to_string();
    parent.status = auth::ACCOUNT_ON.to_string();
    {
        let mut cache = store.lock().await;
        cache.iam_users_map.insert("parent".to_string(), new_user_identity(parent));
        cache.iam_users_map.insert("child".to_string(), new_user_identity(temp_child("child", "parent")));
    }

    let (identity, found) = store.get_user("child");
    assert!(found);
    assert_eq!(identity.credentials.access_key, "child");
}
#[tokio::test]
async fn a_credential_whose_parent_the_revision_index_deleted_is_denied() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    {
        let mut cache = store.lock().await;
        cache.revisions = Some(store.revision_index());
        cache.iam_users_map.insert("child".to_string(), new_user_identity(temp_child("child", "parent")));
    }
    assert!(store.get_user("child").1);

    let tombstone = IamRevision { deleted: true, ..Default::default() };
    store.revision_index().observe(&get_user_identity_path("parent", REG_USER), &serde_json::to_vec(&tombstone).unwrap());

    let (identity, found) = store.get_user("child");
    assert!(!found);
    assert!(identity.credentials.access_key.is_empty());
}

#[tokio::test]
async fn add_user_refuses_a_key_held_by_a_temporary_or_service_credential() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    let mut service = auth::Credentials::default();
    service.access_key = "svckey".to_string();
    service.parent_user = "reader".to_string();
    service.claims.insert(auth::IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::Bool(true));
    {
        let mut cache = store.lock().await;
        cache.iam_users_map.insert("tempkey".to_string(), new_user_identity(temp_child("tempkey", "reader")));
        cache.iam_users_map.insert("svckey".to_string(), new_user_identity(service));
    }

    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    let error = store.add_user(&ctx, "tempkey", request.clone()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "{error:#}");
    let error = store.add_user(&ctx, "svckey", request).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "{error:#}");

    // Neither credential was replaced by a plain user record.
    let cache = store.rlock();
    assert!(cache.iam_users_map["tempkey"].credentials.is_temp());
    assert!(cache.iam_users_map["svckey"].credentials.is_service_account());
}