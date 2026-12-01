use super::*;
use crate::iam_object_store::object_backend_tests::{local_objects, object_store_sys};
use s3lite_time::Timestamp;

// What the store does when the revision protocol and the cache disagree about an edit: the
// record the drive accepted must not stay hidden behind a cached copy the cache refused to
// update, and a peer's edit that lost the race against a deletion is acknowledged, not retried.

fn session(access_key: &str, secret: &str) -> auth::Credentials {
    // A token signed for the account's own secret key: the store reads its claims with that key.
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(2_000_000_000_i64));
    auth::create_new_credentials_with_metadata(access_key, secret, &mut claims, secret).unwrap()
}

#[tokio::test]
async fn add_user_caches_nothing_when_the_drive_refuses_the_record() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    objects.fail_next_write(&path, StorageError::FaultyDisk);

    let error = store.add_user(&ctx, "reader", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(!store.rlock().iam_users_map.contains_key("reader"), "the refused account is not cached");
    assert!(objects.record(&path).is_none(), "and nothing reached the drive");
}

#[tokio::test]
async fn an_edit_that_leaves_a_token_the_store_cannot_read_is_stored_but_dropped_from_the_cache() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let credentials = session("session-key", "unit-test-session-secret");
    let mut identity = new_user_identity(credentials.clone());
    let path = get_user_identity_path("session-key", STS_USER);
    {
        let mut cache = store.lock().await;
        store.save_user_identity(&ctx, &mut cache, StoredIdentityKey::new("session-key", STS_USER), &mut identity).await.unwrap();
        cache.iam_sts_accounts_map.insert("session-key".to_string(), identity.clone());
    }

    // The caller holds the cache lock across the edit, so the guard lives until the edit returns.
    let error = {
        let mut cache = store.lock().await;
        store.edit_stored_identity(&ctx, &mut cache, StoredIdentityKey::new("session-key", STS_USER), Box::new(|stored: &mut UserIdentity| {
            stored.credentials.secret_key = "unit-test-rotated-secret".to_string();
            Ok(())
        })).await.err().unwrap()
    };

    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert_eq!(stored.credentials.secret_key, "unit-test-rotated-secret", "the write the protocol accepted is on the drive");
    assert!(!store.rlock().iam_sts_accounts_map.contains_key("session-key"), "the copy the cache could not verify is gone, so a lookup reloads it");
    assert!(objects.record(&path).is_some());
    let _ = error;
}

#[tokio::test]
async fn refresh_user_groups_ignores_a_peers_edit_older_than_the_deletion_it_reached() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let path = get_user_identity_path("session-key", STS_USER);
    let deleted_at = Timestamp::from_secs_nanos(1_700_000_020, 0);
    objects.insert(&path, marshal_iam_any(&UserIdentity { version: 1, deleted: true, updated_at: deleted_at.clone(), ..Default::default() }).unwrap(), Timestamp::now());

    let refreshed = store.refresh_user_groups(&with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_010, 0)), session("session-key", "unit-test-session-secret"), vec!["devs".to_string()]).await.unwrap();

    assert!(!refreshed, "the key is already a tombstone: nothing was written");
    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert!(stored.deleted);
    assert_eq!(stored.updated_at, deleted_at, "the deletion keeps its own revision");
}