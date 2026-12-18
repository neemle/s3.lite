use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_that_is_not_there_or_cannot_be_read_allows_nothing_and_adds_nothing_to_the_sets_of_policies() {
    let server = server_with_unusable_policies("edges-unusable").await;
    let iam = server.iam();
    let ctx = ctx();
    let ghost = iam.get_user(&ctx, "ghost-user").await.0.credentials;
    let broken = iam.get_user(&ctx, "broken-user").await.0.credentials;

    for user in [&ghost, &broken] {
        let sets = iam.policy_sets_for_explicit_deny(user).await;
        assert!(sets.len() == 1 && sets[0].is_empty(), "no policy of {} can be combined", user.access_key);
        let sets = iam.unread_tag_policy_sets(user).await;
        assert!(sets.len() == 1 && sets[0].is_empty(), "no cached policy of {}", user.access_key);
        assert!(!iam.is_allowed(get_object(&user.access_key, "data", "x")).await);
    }
    assert!(iam.get_combined_policy(&["broken".to_string()]).await.is_err());
    assert!(!iam.does_policy_allow("broken", get_object("anyone", "data", "x")).await, "a policy that cannot be combined denies");
    assert!(iam.does_policy_allow("read-data", get_object("anyone", "data", "x")).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_whose_mapping_cannot_be_read_has_no_policy_sets_and_no_decision() {
    let server = TestServer::start("edges-mapping").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "dora", user_request("dora-secret-key")).await.unwrap();
    store_record(&server, "config/iam/policydb/users/dora.json", b"{not json").await;
    let dora = iam.get_user(&ctx, "dora").await.0.credentials;

    assert!(!iam.is_allowed(get_object("dora", "data", "x")).await, "the policies of the user cannot be told");
    assert!(iam.policy_sets_for_explicit_deny(&dora).await.is_empty());
    assert_eq!(iam.unread_tag_policy_sets(&dora).await.len(), 1, "an unread mapping is no mapping");

    // the mapping of a group of the user cannot be read either; only a group the server knows and has enabled is read
    iam.create_user(&ctx, "erin", user_request("erin-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", vec!["erin".to_string()]).await.unwrap();
    store_record(&server, "config/iam/policydb/groups/devs.json", b"{not json").await;
    let member = auth::Credentials { access_key: "erin".into(), groups: vec!["devs".to_string()], ..Default::default() };
    assert!(iam.policy_sets_for_explicit_deny(&member).await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_derived_credential_takes_its_policies_from_its_role_its_parent_or_its_claims() {
    let server = TestServer::start("edges-derived").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    let role = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("some-role", "").unwrap().string();
    let derived = |extra: &[(&str, serde_json::Value)]| auth::Credentials { claims: claims_of(extra), ..temporary_credentials("dave", &[]) };

    // a role that the server does not know maps to no policy; one that is no ARN gives no answer
    let known_role = derived(&[("roleArn", serde_json::json!(role))]);
    assert_eq!(iam.policy_sets_for_explicit_deny(&known_role).await.len(), 1);
    assert_eq!(iam.unread_tag_policy_sets(&known_role).await.len(), 1);
    let bad_role = derived(&[("roleArn", serde_json::json!("not-an-arn"))]);
    assert!(iam.policy_sets_for_explicit_deny(&bad_role).await.is_empty());
    assert!(iam.unread_tag_policy_sets(&bad_role).await.is_empty());

    // a parent without a mapping: the policy claim of the token names them
    let claimed = derived(&[("", serde_json::json!("read-data"))]);
    assert_eq!(iam.policy_sets_for_explicit_deny(&claimed).await[0].len(), 1);
    assert_eq!(iam.unread_tag_policy_sets(&claimed).await[0].len(), 1);

    // a session policy is a set of its own, and a parent that has a mapping needs no claim
    let session = derived(&[(SESSION_POLICY_NAME_EXTRACTED.as_str(), serde_json::json!(READ_DATA_POLICY))]);
    assert_eq!(iam.policy_sets_for_explicit_deny(&session).await.len(), 2);
    assert_eq!(iam.unread_tag_policy_sets(&session).await.len(), 2);

    // the policy claim decides a request of the token too
    let mut request = get_object("tmp-1", "data", "x");
    request.claims = claims_of(&[("parent", serde_json::json!("dave")), ("", serde_json::json!("read-data"))]);
    assert!(iam.is_allowed_sts(request.clone(), "dave").await, "the claim names a policy that allows the read");
    request.claims = claims_of(&[("parent", serde_json::json!("dave"))]);
    assert!(!iam.is_allowed_sts(request, "dave").await, "no mapping and no claim: nothing to evaluate");

    // a parent that has a mapping needs no claim
    iam.create_user(&ctx, "dave", user_request("dave-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx, user_key("dave"), "read-data").await.unwrap();
    assert_eq!(iam.policy_sets_for_explicit_deny(&derived(&[])).await[0].len(), 1);
    iam.set_users_sys_type(iam.get_users_sys_type());
    assert!(iam.identity_record("dave").unwrap().1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_and_a_service_account_are_decided_for_by_the_policies_of_their_parent() {
    let server = server_with_unusable_policies("edges-parent").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "plain", user_request("plain-secret-key1")).await.unwrap();
    iam.create_user(&ctx, "damaged", user_request("damaged-secret-key")).await.unwrap();
    store_record(&server, "config/iam/policydb/users/damaged.json", b"{not json").await;
    let claims = |parent: &str, extra: &[(&str, serde_json::Value)]| {
        let mut claims = claims_of(&[("parent", serde_json::json!(parent)), ("sa-policy", serde_json::json!("inherited-policy"))]);
        claims.extend(claims_of(extra));
        claims
    };
    let request = |parent: &str, extra: &[(&str, serde_json::Value)]| policy::Args { claims: claims(parent, extra), ..get_object("child", "data", "x") };

    // the owner's children may do what the owner may
    assert!(iam.is_allowed_sts(request(ROOT_ACCESS_KEY, &[]), ROOT_ACCESS_KEY).await);
    assert!(iam.is_allowed_service_account(request(ROOT_ACCESS_KEY, &[]), ROOT_ACCESS_KEY).await);
    // policies that cannot be combined, that are not there, or that the parent has not got
    for parent in ["broken-user", "ghost-user", "plain", "damaged"] {
        assert!(!iam.is_allowed_sts(request(parent, &[]), parent).await, "{parent}");
        assert!(!iam.is_allowed_service_account(request(parent, &[]), parent).await, "{parent}");
    }
    // a claim names the policy of a parent that has none, and a role that is no ARN names none
    let claimed = request("plain", &[("", serde_json::json!(["read-data"]))]);
    assert!(iam.is_allowed_sts(claimed.clone(), "plain").await);
    assert!(iam.is_allowed_service_account(claimed, "plain").await);
    let bad_role = request("plain", &[("roleArn", serde_json::json!("not-an-arn"))]);
    assert!(!iam.is_allowed_sts(bad_role.clone(), "plain").await);
    assert!(!iam.is_allowed_service_account(bad_role, "plain").await);
    let known_role = request("plain", &[("roleArn", serde_json::json!(s3lite_kernel::domain::kernel::arn::new_iam_role_arn("r", "").unwrap().string()))]);
    assert!(!iam.is_allowed_sts(known_role.clone(), "plain").await);
    assert!(!iam.is_allowed_service_account(known_role, "plain").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_without_a_store_refuses_every_request_that_needs_one() {
    let server = TestServer::start("edges-bare-iam").await;
    let bare = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    let ctx = ctx();
    assert!(!bare.initialized());
    assert!(bare.info_policy("x").is_err());
    assert!(bare.identity_record("x").is_err());
    assert!(bare.is_temp_user("x").is_err());
    assert!(bare.list_policies(&ctx, "").await.is_err());
    assert!(bare.list_policy_docs(&ctx, "").await.is_err());
    assert!(bare.set_policy(&ctx, "x", policy::Policy::default()).await.is_err());
    assert!(bare.delete_policy(&ctx, "x", false).await.is_err());
    assert!(bare.revoke_tokens(&ctx, "x", "").await.is_err());
    assert!(bare.current_policies("x").await.is_err());
    assert!(bare.delete_user(&ctx, "x", false).await.is_err());
    assert!(bare.create_user(&ctx, "x", user_request("x-secret-key-12")).await.is_err());
    assert!(bare.set_user_status(&ctx, "x", admin_types::ACCOUNT_ENABLED).await.is_err());
    assert!(bare.set_temp_user(&ctx, "x", auth::Credentials::default(), "").await.is_err());
    assert!(bare.list_users(&ctx).await.is_err());
    assert!(bare.list_ldap_users(&ctx).await.is_err());
    assert!(bare.list_bucket_users(&ctx, "b").await.is_err());
    assert!(bare.list_groups(&ctx).await.is_err());
    assert!(bare.list_service_accounts(&ctx, "x").await.is_err());
    assert!(bare.list_sts_accounts(&ctx, "x").await.is_err());
    assert!(bare.list_all_access_keys(&ctx).await.is_err());
    assert!(bare.update_service_account(&ctx, "x", UpdateServiceAccountOpts::default()).await.is_err());
    assert!(bare.get_service_account(&ctx, "x").await.is_err());
    assert!(bare.new_service_account(&ctx, "x", Vec::new(), NewServiceAccountOpts::default()).await.is_err());
    assert!(bare.policy_db_get("x", &[]).await.is_err());
    assert!(bare.get_user_info(&ctx, "x").await.is_err());
    assert!(bare.policy_db_set(&ctx, user_key("x"), "p").await.is_err());
    assert!(bare.policy_db_update_builtin(&ctx, true, admin_types::PolicyAssociationReq::default()).await.is_err());
    assert!(bare.policy_db_update_ldap(&ctx, true, admin_types::PolicyAssociationReq::default()).await.is_err());
    assert!(bare.query_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.is_err());
    assert!(bare.query_ldap_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.is_err());
    assert!(bare.add_users_to_group(&ctx, "g", Vec::new()).await.is_err());
    assert!(bare.remove_users_from_group(&ctx, "g", Vec::new()).await.1.is_err());
    assert!(bare.set_group_status(&ctx, "g", true).await.is_err());
    assert!(bare.get_group_description("g").await.is_err());
    assert!(text(bare.load_group(&ctx, "g").await).contains("not initialized"));
    assert!(bare.load_policy(&ctx, "p").await.is_err());
    assert!(bare.load_policy_mapping(&ctx, "u", REG_USER, false).await.is_err());
    assert!(bare.load_user_by_access_key(&ctx, "u", REG_USER).await.is_err());
    assert!(bare.load_user_after_delete(&ctx, "u").await.is_err());
    assert!(bare.load_service_account(&ctx, "u").await.is_err());
    assert!(!bare.is_allowed_locally(get_object("u", "b", "o")).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_that_has_not_loaded_its_data_looks_a_key_up_in_the_storage() {
    let server = TestServer::start("edges-idle").await;
    let idle = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    idle.init_store(server.objects(), None);
    let ctx = ctx();
    server.iam().create_user(&ctx, "erin", user_request("erin-secret-key")).await.unwrap();

    assert!(idle.check_key(&ctx, "erin").await.unwrap().1, "the user is found in the storage");
    assert!(!idle.check_key(&ctx, "nobody").await.unwrap().1);
    store_record(&server, "config/iam/users/zed/identity.json", b"{not json").await;
    assert!(idle.check_key(&ctx, "zed").await.is_err(), "a record that cannot be read is no answer");
    assert!(idle.get_user_info(&ctx, "erin").await.is_ok());
    assert!(idle.get_user_info(&ctx, "nobody").await.is_err(), "the storage was asked and does not know the user");

    // a request that waits for the data to load is given up with its context
    let gone = ctx.child();
    gone.cancel();
    assert!(idle.list_users(&gone).await.is_err());
    assert!(idle.list_bucket_users(&gone, "b").await.is_err());
    assert!(idle.list_groups(&gone).await.is_err());
    assert!(idle.list_service_accounts(&gone, "erin").await.is_err());
    assert!(idle.list_sts_accounts(&gone, "erin").await.is_err());
    assert!(idle.list_all_access_keys(&gone).await.is_err());
    assert!(idle.query_policy_entities(&gone, admin_types::PolicyEntitiesQuery::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_that_may_be_allowed_is_told_so_by_who_it_is_and_what_its_policy_sets_hold() {
    use crate::iam_plugin::request_ctx;
    let server = TestServer::start("edges-could-allow").await;
    let auth = AuthCtx::of(server.app);
    let head = head_of_request();
    let target = ObjRef { bucket: "bucket", object: "key" };

    // the owner is allowed, whoever it claims to be
    let owner = request_ctx(&auth::Credentials::default(), true, "bucket");
    assert!(can_potentially_allow_action_with(&auth, &owner, &head, policy::GET_OBJECT_ACTION, target).await);
    // a credential that carries the name of the root user with another parent has no policy, and the root is allowed anything
    let odd = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), parent_user: "someone".into(), ..Default::default() };
    assert!(can_potentially_allow_action_with(&auth, &request_ctx(&odd, false, "bucket"), &head, policy::GET_OBJECT_ACTION, target).await);

    // an anonymous caller: the statements of the bucket policy that do not name the action ask for no tags
    server.make_bucket("public").await;
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Principal":"*","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::public/*"]}]}"#;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    metadata.update(&ctx(), "public", BUCKET_POLICY_CONFIG, document.as_bytes().to_vec()).await.unwrap();
    let anonymous = request_ctx(&auth::Credentials::default(), false, "public");
    assert!(policy_existing_object_tags_with(&auth, &anonymous, &head, policy::GET_OBJECT_ACTION).await.is_empty());
}
