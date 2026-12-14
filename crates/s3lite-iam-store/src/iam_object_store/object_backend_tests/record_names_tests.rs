use super::*;
use s3lite_types::domain::types::RequestError;

// The name of an IAM record is a folder or a file of the storage: a write keeps it inside the folder
// of its kind, and names that hold "/" (distinguished names among them) are stored and loaded as before.

const BAD: &str = "../spare/zz";

fn user_request() -> admin_types::AddOrUpdateUserReq {
    admin_types::AddOrUpdateUserReq {
        secret_key: auth::generate_credentials().1,
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }
}

fn account(key: &str, parent: &str) -> auth::Credentials {
    let secret = auth::generate_credentials().1;
    let mut claims = serde_json::Map::from_iter([
        (PARENT_CLAIM.to_owned(), serde_json::json!(parent)),
        (iam_policy_claim_name_sa(), serde_json::json!(INHERITED_POLICY_TYPE)),
    ]);
    let mut credentials = auth::create_new_credentials_with_metadata(key, &secret, &mut claims, &secret).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials
}

fn mapping_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

fn refused<T: std::fmt::Debug>(result: anyhow::Result<T>, what: &str) {
    let error = result.expect_err(what);
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{what}: {error:#}");
}

#[tokio::test]
async fn a_record_name_with_a_dot_segment_is_refused() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();

    refused(store.add_user(&ctx, BAD, user_request()).await, "user");
    refused(store.set_policy(&ctx, BAD, audit_policy()).await, "policy");
    refused(store.add_users_to_group(&ctx, BAD, Vec::new()).await, "group");
    refused(store.policy_db_set(&ctx, mapping_key(BAD), "audit").await, "mapping");
    refused(store.add_service_account(&ctx, account(BAD, "reader")).await, "service account");

    for path in ["spare/zz/identity.json", "spare/zz/policy.json", "spare/zz/members.json", "policydb/spare/zz.json"] {
        assert!(objects.record(&format!("config/iam/{path}")).is_none(), "{path}");
    }
}

async fn write_slash_names(store: &IAMStoreSys, ctx: &Ctx) {
    store.set_policy(ctx, "team/audit", audit_policy()).await.unwrap();
    store.add_user(ctx, "team/reader", user_request()).await.unwrap();
    store.add_users_to_group(ctx, "team/..devs", vec!["team/reader".to_owned()]).await.unwrap();
    store.add_service_account(ctx, account("team/key01", "team/reader")).await.unwrap();
    store.policy_db_set(ctx, mapping_key("cn=a/b,dc=example"), "team/audit").await.unwrap();
}

#[tokio::test]
async fn record_names_with_a_slash_are_stored_and_loaded() {
    let (storage, objects) = local_objects();
    let auth = storage.auth;
    let ctx = Ctx::background();
    write_slash_names(&object_store_sys(storage), &ctx).await;

    let reader = new_iam_object_store(Some(objects.clone()), SRV_USERS_SYS_TYPE.to_owned(), auth);
    let mut cache = new_iam_cache();
    reader.load_all_from_obj_store(&ctx, &mut cache, false).await.unwrap();

    assert!(cache.iam_users_map.contains_key("team/reader"));
    assert!(cache.iam_users_map.contains_key("team/key01"));
    assert!(cache.iam_groups_map.contains_key("team/..devs"));
    assert!(cache.iam_policy_docs_map.contains_key("team/audit"));
    assert_eq!(cache.iam_user_policy_map.get("cn=a/b,dc=example").unwrap().policies, "team/audit");
}

const ROOTS: [&str; 5] = ["users/identity.json", "service-accounts/identity.json", "groups/members.json", "policies/policy.json", "policydb/users/.json"];

async fn accepted_writes(store: &IAMStoreSys, ctx: &Ctx, name: &str) -> Vec<String> {
    let writes = [
        ("user", store.add_user(ctx, name, user_request()).await.is_ok()),
        ("policy", store.set_policy(ctx, name, audit_policy()).await.is_ok()),
        ("group", store.add_users_to_group(ctx, name, Vec::new()).await.is_ok()),
        ("mapping", store.policy_db_set(ctx, mapping_key(name), "audit").await.is_ok()),
    ];
    writes.into_iter().filter(|(_, accepted)| *accepted).map(|(kind, _)| format!("{kind} {name}")).collect()
}

#[tokio::test]
async fn a_name_with_no_segment_writes_no_record() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();

    let mut accepted = Vec::new();
    for name in ["/", "///", "."] {
        accepted.extend(accepted_writes(&store, &ctx, name).await);
    }
    if store.add_service_account(&ctx, account("///", "reader")).await.is_ok() {
        accepted.push("service account ///".to_owned());
    }
    // The mapping of "." is the file "..json": a record of its own inside the folder of the mappings.
    accepted.retain(|write| write != "mapping .");

    let written: Vec<&str> = ROOTS.into_iter().filter(|path| objects.record(&format!("config/iam/{path}")).is_some()).collect();
    assert!(accepted.is_empty() && written.is_empty(), "accepted {accepted:?}, written {written:?}");
}

// An absent record of a refused name is not created, not even as a removal; a stored one can be removed, and only that.
async fn only_a_removal_is_written(storage: &IAMObjectStore, name: &str) {
    let ctx = Ctx::background();
    let path = get_user_identity_path(name, REG_USER);
    let target = || IamRevisionTarget { path: &path, opts: Vec::new() };
    let removal = || UserIdentity { version: 1, deleted: true, ..Default::default() };
    let secret = auth::generate_credentials().1;
    let mut identity = new_user_identity(auth::create_credentials("reader", &secret).unwrap());

    refused(save_iam_revision(&storage.auth, &ctx, storage, target(), &mut removal()).await, "absent");
    storage.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    refused(save_iam_revision(&storage.auth, &ctx, storage, target(), &mut identity).await, "edit");
    save_iam_revision(&storage.auth, &ctx, storage, target(), &mut removal()).await.unwrap();

    let mut stored = UserIdentity::default();
    storage.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert!(stored.deleted, "{name}");
}

#[tokio::test]
async fn a_stored_record_of_a_refused_name_can_still_be_removed() {
    let (storage, _objects) = local_objects();

    for name in ["team/ ..", "."] {
        only_a_removal_is_written(&storage, name).await;
    }
}
