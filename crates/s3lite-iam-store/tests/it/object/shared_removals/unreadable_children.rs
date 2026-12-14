//! A derived credential whose claims cannot be read. An administrator's removal made here is later than whatever is
//! stored, so the parent the record names decides; any other removal may be older than the credential, which only its
//! claims could tell, so it stays and the removal reports it.
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::iam::STS_USER;
use s3lite_types::reloc::iam::SVC_USER;
use s3lite_iam_store::account;
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, save, shared_store};
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::{GroupInfo, IAM_PARENT_REVOCATION_CLAIM, MappedPolicy, UserIdentity, get_group_info_path, get_mapped_policy_path, get_user_identity_path, new_user_identity, with_iam_replication_time};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

// A token signed with a key this node does not hold, as one signed with a root secret that was replaced since.
fn child_of_another_key(access_key: &str, parent: &str) -> UserIdentity {
    let mut claims = serde_json::Map::from_iter([
        ("exp".into(), serde_json::json!(4_900_000_000_u64)),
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

fn group(members: &[&str]) -> GroupInfo {
    let members = members.iter().map(|member| member.to_string()).collect();
    GroupInfo { version: 1, members, updated_at: Timestamp::now(), ..Default::default() }
}

fn members(objects: &MemoryObjects) -> Vec<String> {
    serde_json::from_slice::<GroupInfo>(&objects.record(&get_group_info_path("readers")).unwrap()).unwrap().members
}

// The user "doomed" with a token, a service account, a group membership and a policy mapping; "kept" has a token.
async fn user_with_dependents(objects: &Arc<MemoryObjects>) -> [String; 4] {
    let writer = shared_store(objects);
    let paths = [
        get_user_identity_path("unread-token", STS_USER),
        get_user_identity_path("SVCUNREAD001", SVC_USER),
        get_mapped_policy_path("doomed", REG_USER, false),
        get_user_identity_path("other-token", STS_USER),
    ];
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &identity("kept"), &get_user_identity_path("kept", REG_USER)).await;
    save(&writer, &child_of_another_key("unread-token", "doomed"), &paths[0]).await;
    save(&writer, &child_of_another_key("SVCUNREAD001", "doomed"), &paths[1]).await;
    save(&writer, &group(&["doomed", "kept"]), &get_group_info_path("readers")).await;
    save(&writer, &MappedPolicy { version: 1, policies: "audit".into(), ..Default::default() }, &paths[2]).await;
    save(&writer, &child_of_another_key("other-token", "kept"), &paths[3]).await;
    paths
}

#[tokio::test]
async fn an_administrators_removal_takes_the_children_that_the_records_name() {
    let objects = Arc::new(MemoryObjects::shared());
    let [token, account, mapping, other] = user_with_dependents(&objects).await;

    object_store_sys(shared_store(&objects)).delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    let user = get_user_identity_path("doomed", REG_USER);
    for (gone, what) in [(&token, "token"), (&account, "service account"), (&mapping, "mapping"), (&user, "user")] {
        assert_eq!(objects.record(gone), None, "{what}");
    }
    assert_eq!(members(&objects), ["kept"]);
    assert!(objects.record(&other).is_some(), "a child of another user is not asked about");
}

#[tokio::test]
async fn a_replicated_removal_keeps_and_reports_a_child_whose_claims_cannot_be_read() {
    let objects = Arc::new(MemoryObjects::shared());
    let [token, account, ..] = user_with_dependents(&objects).await;
    let replicated = with_iam_replication_time(&Ctx::background(), Timestamp::now());

    let removed = object_store_sys(shared_store(&objects)).delete_user(&replicated, "doomed", REG_USER).await;

    assert!(removed.is_err(), "the removal is not complete");
    assert!(objects.record(&token).is_some() && objects.record(&account).is_some());
}

#[tokio::test]
async fn the_purge_of_external_users_is_no_administrators_removal() {
    let objects = Arc::new(MemoryObjects::shared());
    let [token, account, ..] = user_with_dependents(&objects).await;
    let store = object_store_sys(shared_store(&objects));
    store.lock().await.iam_users_map.insert("doomed".into(), identity("doomed"));

    let purged = store.delete_users(&Ctx::background(), vec!["doomed".into()]).await;

    assert!(purged.is_err());
    assert!(objects.record(&token).is_some() && objects.record(&account).is_some());
}

#[tokio::test]
async fn a_removal_that_cannot_read_the_policy_mapping_changes_nothing() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let [token, account, mapping, _] = user_with_dependents(&objects).await;
    objects.insert(&mapping, vec![0xff, 0xfe, 0x00, 0x01], Timestamp::now());

    assert!(object_store_sys(shared_store(&objects)).delete_user(&ctx, "doomed", REG_USER).await.is_err());

    let user = get_user_identity_path("doomed", REG_USER);
    for (kept, what) in [(&token, "token"), (&account, "service account"), (&mapping, "mapping"), (&user, "user")] {
        assert!(objects.record(kept).is_some(), "{what}");
    }
    assert_eq!(members(&objects), ["doomed", "kept"]);
}

#[tokio::test]
async fn a_token_of_another_user_that_cannot_be_read_is_no_failure_of_a_removal() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let other = get_user_identity_path("other-token", STS_USER);
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &child_of_another_key("other-token", "kept"), &other).await;

    object_store_sys(shared_store(&objects)).delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    assert!(objects.record(&other).is_some());
}
