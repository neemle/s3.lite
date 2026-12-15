//! The derived credentials of a removed user go with it, also those that only the store holds.
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::iam::STS_USER;
use s3lite_types::reloc::iam::SVC_USER;
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, kept, save, shared_store};
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::{IAM_PARENT_REVOCATION_CLAIM, UserIdentity, get_user_identity_path, new_user_identity};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

fn service_account(access_key: &str, parent: &str) -> UserIdentity {
    let mut child = identity(access_key);
    child.credentials.parent_user = parent.into();
    child
}

fn token(access_key: &str, parent: &str) -> UserIdentity {
    let mut child = service_account(access_key, parent);
    child.credentials.session_token = "session".into();
    child.credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
    child
}

#[tokio::test]
async fn children_that_no_cache_holds_are_removed_with_their_parent() {
    let objects = Arc::new(MemoryObjects::shared());
    let parent = get_user_identity_path("doomed", REG_USER);
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let session = get_user_identity_path("child-token", STS_USER);
    let other = get_user_identity_path("SVCOTHER001", SVC_USER);
    let writer = shared_store(&objects);
    save(&writer, &identity("doomed"), &parent).await;
    save(&writer, &service_account("SVCCHILD001", "doomed"), &account).await;
    save(&writer, &token("child-token", "doomed"), &session).await;
    save(&writer, &service_account("SVCOTHER001", "kept"), &other).await;

    object_store_sys(shared_store(&objects))
        .delete_user(&Ctx::background(), "doomed", REG_USER)
        .await
        .unwrap();

    for (child, kind) in [(&account, "service account"), (&session, "token")] {
        assert_eq!(objects.record(child), None, "{kind}");
        assert!(objects.record(&kept(child)).is_some(), "{kind}");
    }
    assert!(objects.record(&other).is_some(), "a child of another user stays");
}

#[tokio::test]
async fn a_child_that_could_not_be_removed_is_reported_and_removed_by_the_repeat() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let garbled = get_user_identity_path("SVCGARBLED1", SVC_USER);
    let writer = shared_store(&objects);
    save(
        &writer,
        &identity("doomed"),
        &get_user_identity_path("doomed", REG_USER),
    )
    .await;
    save(&writer, &service_account("SVCCHILD001", "doomed"), &account).await;
    let store = object_store_sys(shared_store(&objects));

    objects.fail_next_walk(StorageError::FaultyDisk);
    assert!(
        store.delete_user(&ctx, "doomed", REG_USER).await.is_err(),
        "the listing failed"
    );

    objects.insert(&garbled, vec![0xff, 0xfe, 0x00, 0x01], Timestamp::now());
    objects.fail_next_delete(&account, StorageError::FaultyDisk);
    assert!(
        store.delete_user(&ctx, "doomed", REG_USER).await.is_err(),
        "a deletion and a read failed"
    );
    assert!(objects.record(&account).is_some());

    writer.delete_iam_config(&ctx, &garbled).await.unwrap();
    store.delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert_eq!(objects.record(&account), None);
}

#[tokio::test]
async fn a_token_issued_after_the_removal_stays_and_a_record_gone_meanwhile_is_no_failure() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let mut claims = serde_json::Map::from_iter([
        ("exp".into(), serde_json::json!(4_900_000_000_u64)),
        (
            IAM_PARENT_REVOCATION_CLAIM.into(),
            serde_json::json!("2126-01-01T00:00:00Z"),
        ),
    ]);
    // The token is signed with its own secret key, which is what reads its claims back.
    let (_, secret) = auth::generate_credentials();
    let mut credentials =
        auth::create_new_credentials_with_metadata("later-token", &secret, &mut claims, &secret).unwrap();
    credentials.parent_user = "doomed".into();
    let later = get_user_identity_path("later-token", STS_USER);
    save(&writer, &new_user_identity(credentials), &later).await;
    save(
        &writer,
        &identity("doomed"),
        &get_user_identity_path("doomed", REG_USER),
    )
    .await;
    let mut ghost = s3lite_types::cmd::ObjectInfo::default();
    ghost.name = "config/iam/service-accounts/ghost/identity.json".into();
    objects.queue_walk_item(ItemOrErr { item: ghost, err: None });

    object_store_sys(shared_store(&objects))
        .delete_user(&Ctx::background(), "doomed", REG_USER)
        .await
        .unwrap();

    assert!(objects.record(&later).is_some());
}
