//! A derived credential whose claims cannot be read now may prove that it was issued after the removal of its parent:
//! without them it is not known to be a child of the removed user, so it stays and the removal reports it.
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, removed_identity, save, shared_store};
use crate::internal::auth;
use crate::{IAM_PARENT_REVOCATION_CLAIM, REG_USER, STS_USER, SVC_USER, UserIdentity, get_user_identity_path, new_user_identity};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

const EXPIRES_LATER: u64 = 4_900_000_000;
const EXPIRED: u64 = 1_700_000_000;

// A token signed with a key this node does not hold, as one of a site group before the group is loaded.
fn child_of_another_key(access_key: &str, parent: &str, expires: u64) -> UserIdentity {
    let mut claims = serde_json::Map::from_iter([
        ("exp".into(), serde_json::json!(expires)),
        (IAM_PARENT_REVOCATION_CLAIM.into(), serde_json::json!("2126-01-01T00:00:00Z")),
    ]);
    let (_, secret) = auth::generate_credentials();
    let (_, other_key) = auth::generate_credentials();
    let mut credentials = auth::create_new_credentials_with_metadata(access_key, &secret, &mut claims, &other_key).unwrap();
    credentials.parent_user = parent.into();
    let mut child = new_user_identity(credentials);
    child.updated_at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    child
}

#[tokio::test]
async fn a_removal_keeps_and_reports_a_child_whose_claims_cannot_be_read_now() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let unread = get_user_identity_path("unread-token", STS_USER);
    let expired = get_user_identity_path("expired-token", STS_USER);
    let other = get_user_identity_path("other-token", STS_USER);
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &identity("kept"), &get_user_identity_path("kept", REG_USER)).await;
    save(&writer, &child_of_another_key("unread-token", "doomed", EXPIRES_LATER), &unread).await;
    save(&writer, &child_of_another_key("expired-token", "doomed", EXPIRED), &expired).await;
    save(&writer, &child_of_another_key("other-token", "kept", EXPIRES_LATER), &other).await;

    let removed = object_store_sys(shared_store(&objects)).delete_user(&Ctx::background(), "doomed", REG_USER).await;

    assert!(objects.record(&unread).is_some(), "nothing proves when it was issued");
    assert!(removed.is_err(), "the removal is not complete");
    assert_eq!(objects.record(&expired), None, "an expired credential needs no proof");
    assert!(objects.record(&other).is_some());
}

#[tokio::test]
async fn a_token_of_another_user_that_cannot_be_read_is_no_failure_of_a_removal() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let other = get_user_identity_path("other-token", STS_USER);
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &child_of_another_key("other-token", "kept", EXPIRES_LATER), &other).await;

    object_store_sys(shared_store(&objects)).delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    assert!(objects.record(&other).is_some());
}

#[tokio::test]
async fn a_load_that_finishes_a_removal_keeps_a_child_whose_claims_cannot_be_read_now() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let unread = get_user_identity_path("SVCUNREAD001", SVC_USER);
    save(&writer, &child_of_another_key("SVCUNREAD001", "doomed", EXPIRES_LATER), &unread).await;
    save(&writer, &removed_identity(), &get_user_identity_path("doomed", REG_USER)).await;

    object_store_sys(shared_store(&objects)).load_iam_cache(&Ctx::background(), true).await.unwrap();

    assert!(objects.record(&unread).is_some());
}
