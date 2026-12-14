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
