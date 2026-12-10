use super::*;

#[test]
fn a_derived_credential_that_names_no_session_policy_has_none() {
    assert!(session_policy_of(&auth::Credentials::default(), true).is_none());
    assert!(session_policy_of(&auth::Credentials::default(), false).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_embeds_the_session_policy_it_was_given_or_inherits_the_policy_of_its_parent() {
    let server = TestServer::start("edges-embedded").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let create = |name: &'static str, extra: NewServiceAccountOpts| {
        let (iam, ctx) = (iam.clone(), ctx.clone());
        async move {
            let options = NewServiceAccountOpts { access_key: name.into(), secret_key: format!("{name}-secret-key"), ..extra };
            iam.new_service_account(&ctx, "alice", Vec::new(), options).await.unwrap();
            iam.get_service_account(&ctx, name).await.unwrap().1.is_some()
        }
    };
    let claim = |value: serde_json::Value| serde_json::Map::from_iter([(policy::SESSION_POLICY_NAME.to_string(), value)]);

    // an empty session policy is kept, with the default version, when the caller asks to
    let kept = NewServiceAccountOpts { session_policy: Some(policy::Policy::default()), preserve_empty_embedded_policy: true, ..Default::default() };
    assert!(create("sa-kept", kept).await);
    let dropped = NewServiceAccountOpts { session_policy: Some(policy::Policy::default()), ..Default::default() };
    assert!(!create("sa-dropped", dropped).await);
    let versioned = NewServiceAccountOpts { session_policy: Some(policy::Policy { version: "2012-10-17".to_string(), ..Default::default() }), preserve_empty_embedded_policy: true, ..Default::default() };
    assert!(create("sa-versioned", versioned).await);
    // a snapshot of an account carries the encoded policy as a claim: it is kept when it says something
    let raw = NewServiceAccountOpts { preserve_empty_embedded_policy: true, claims: claim(serde_json::json!("e30=")), ..Default::default() };
    assert!(create("sa-raw", raw).await);
    for (name, value) in [("sa-blank", Some(serde_json::json!(""))), ("sa-number", Some(serde_json::json!(1))), ("sa-none", None)] {
        let claims = value.map(claim).unwrap_or_default();
        assert!(!create(name, NewServiceAccountOpts { preserve_empty_embedded_policy: true, claims, ..Default::default() }).await, "{name}");
    }
    // the decoded policy of an old snapshot, and a policy claim next to an explicit policy, are not taken over
    let decoded = serde_json::Map::from_iter([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!("x")), (policy::SESSION_POLICY_NAME.to_string(), serde_json::json!("e30="))]);
    assert!(!create("sa-old", NewServiceAccountOpts { session_policy: Some(policy::Policy::default()), claims: decoded, ..Default::default() }).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_that_is_no_service_account_is_refused() {
    let server = TestServer::start("edges-accounts").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    assert!(iam.get_service_account(&ctx, "alice").await.is_err(), "a user is no service account");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_credential_of_the_site_replicator_is_taken_once_from_the_storage() {
    let server = TestServer::start("edges-replicator").await;
    let iam = server.iam();
    let ctx = ctx();
    let options = NewServiceAccountOpts { access_key: SITE_REPLICATOR_SVC_ACC.to_string(), secret_key: "replicator-secret-key".to_string(), allow_site_replicator_account: true, ..Default::default() };
    iam.new_service_account(&ctx, ROOT_ACCESS_KEY, Vec::new(), options).await.unwrap();
    iam.load(&ctx, false).await.unwrap();
    assert!(server.app.repl.site_replicator_cred.is_valid());
    iam.load(&ctx, false).await.unwrap();
    assert!(server.app.repl.site_replicator_cred.is_valid(), "the second load leaves it as it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_is_not_attached_to_a_temporary_user_to_the_root_or_to_a_user_that_is_not_there() {
    let server = TestServer::start("edges-attach").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let credentials = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &credentials.access_key, credentials.clone(), "").await.unwrap();
    let attach = |user: &str| admin_types::PolicyAssociationReq { user: user.to_string(), policies: vec!["read-data".to_string()], ..Default::default() };

    for user in [credentials.access_key.as_str(), ROOT_ACCESS_KEY, "nobody"] {
        assert!(iam.policy_db_update_builtin(&ctx, true, attach(user)).await.is_err(), "{user}");
    }
    iam.policy_db_update_builtin(&ctx, true, attach("alice")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_is_not_made_for_a_parent_that_is_gone_or_nameless_and_is_not_read_from_a_credential_that_is_none() {
    let server = TestServer::start("edges-parents").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "bob", false).await.unwrap();
    assert!(iam.new_service_account(&ctx, "", Vec::new(), NewServiceAccountOpts::default()).await.is_err(), "no parent");
    assert!(iam.new_service_account(&ctx, "bob", Vec::new(), NewServiceAccountOpts::default()).await.is_err(), "the parent was deleted");

    // a temporary credential is no service account, and an embedded policy that cannot be read is an error
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let temporary = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    assert!(iam.get_service_account(&ctx, &temporary.access_key).await.is_err());
    let claims = serde_json::Map::from_iter([(policy::SESSION_POLICY_NAME.to_string(), serde_json::json!("!!!"))]);
    let options = NewServiceAccountOpts { access_key: "sa-unreadable".into(), secret_key: "sa-unreadable-secret".into(), preserve_empty_embedded_policy: true, claims, ..Default::default() };
    assert!(iam.new_service_account(&ctx, "alice", Vec::new(), options).await.is_err(), "a session policy claim that is no policy");

    // a group that is not there cannot lose its members
    assert!(iam.remove_users_from_group(&ctx, "no-such-group", Vec::new()).await.1.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policies_a_batch_job_is_judged_by_follow_from_its_submitter_its_role_and_its_claims() {
    let server = TestServer::start("edges-batch").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx, "plain", user_request("plain-secret-key1")).await.unwrap();
    let snapshot = iam.store().batch_snapshot(&ctx).await;
    let request = |claims: &[(&str, serde_json::Value)]| policy::Args { claims: claims_of(claims), ..get_object("job", "data", "x") };
    let job = |parent: &str, temp: bool, claims: &[(&str, serde_json::Value)]| BatchJobPrincipal { access_key: "job".into(), parent_user: parent.into(), temp, service: !temp, claims: claims_of(claims), ..Default::default() };
    let role = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("some-role", "").unwrap().string();
    let judged = |principal: BatchJobPrincipal, args: policy::Args, with_mapped: bool| {
        let (iam, snapshot) = (iam.clone(), &snapshot);
        async move { iam.batch_local_policies(&principal, &args, with_mapped, Some(snapshot)).await }
    };

    // the root account and its children are judged by no mapped policy; the owner by none at all
    let root = BatchJobPrincipal { typ: BATCH_SUBMITTER_ROOT.into(), ..Default::default() };
    assert!(judged(root, request(&[]), true).await.unwrap().0.is_some());
    assert!(judged(job(ROOT_ACCESS_KEY, true, &[]), request(&[]), true).await.unwrap().1.is_none());
    let owner = policy::Args { is_owner: true, ..request(&[]) };
    assert_eq!(judged(job("plain", true, &[]), owner, true).await.unwrap().0.is_none(), true);
    // a role names the policies, and a role that is no ARN is an error
    assert!(judged(job("plain", true, &[]), request(&[("roleArn", serde_json::json!(role))]), true).await.unwrap().0.is_some());
    assert!(judged(job("plain", true, &[]), request(&[("roleArn", serde_json::json!("not-an-arn"))]), true).await.is_err());
    // a parent that has no mapping is judged by the policies of the claims, when there are any
    let claimed = judged(job("plain", false, &[]), request(&[("", serde_json::json!("read-data"))]), true).await.unwrap().0.unwrap();
    assert!(claimed.is_allowed(&get_object("job", "data", "x")));
    let unclaimed = judged(job("plain", false, &[]), request(&[]), true).await.unwrap().0.unwrap();
    assert!(!unclaimed.is_allowed(&get_object("job", "data", "x")));
    // without the mapped policies only a session policy is left
    assert_eq!(judged(job("plain", false, &[]), request(&[]), false).await.unwrap().1.is_none(), true);
    let session = [(SESSION_POLICY_NAME_EXTRACTED.as_str(), serde_json::json!(READ_DATA_POLICY))];
    assert!(judged(job("plain", true, &session), request(&[]), false).await.unwrap().1.is_some());
    let inherits = [("sa-policy", serde_json::json!("inherited-policy"))];
    assert!(judged(job("plain", false, &inherits), request(&[]), false).await.unwrap().1.is_none());
    // a regular user is judged by its own mapping
    let user = BatchJobPrincipal { access_key: "plain".into(), ..Default::default() };
    assert!(judged(user, request(&[]), true).await.unwrap().0.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_of_a_cluster_logs_its_first_load_and_tells_the_peers_of_a_group_and_a_service_account_by_its_handle() {
    let server = TestServer::start("edges-cluster").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    server.iam().load(&ctx(), true).await.unwrap();

    let handle = server.app.iam.iam_sys.read().clone().unwrap();
    handle.notify_for_group(&ctx(), "some-group").await;
    handle.notify_for_service_account(&ctx(), "some-account").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batch_job_reads_the_policies_the_cache_lacks_from_the_storage_and_stops_at_one_it_cannot_read() {
    let server = server_with_unusable_policies("edges-batch-lazy").await;
    let iam = server.iam();
    let ctx = ctx();
    let document = PolicyDoc { version: 1, policy: policy_of(READ_DATA_POLICY), ..Default::default() };
    store_record(&server, "config/iam/policies/late/policy.json", &serde_json::to_vec(&document).unwrap()).await;
    iam.create_user(&ctx, "late-user", user_request("late-user-secret")).await.unwrap();
    map_user(&server, "late-user", "late").await;
    let snapshot = iam.store().batch_snapshot(&ctx).await;
    let judged = |user: &'static str| {
        let (iam, snapshot) = (iam.clone(), &snapshot);
        async move { iam.batch_local_policies(&BatchJobPrincipal { access_key: user.into(), ..Default::default() }, &get_object(user, "data", "x"), true, Some(snapshot)).await }
    };

    let late = judged("late-user").await.unwrap().0.unwrap();
    assert!(late.is_allowed(&get_object("late-user", "data", "x")), "the policy was read from the storage");
    let ghost = judged("ghost-user").await.unwrap().0.unwrap();
    assert!(!ghost.is_allowed(&get_object("ghost-user", "data", "x")), "a policy that is confirmed absent takes no part");
    assert!(judged("broken-user").await.is_err(), "a policy that cannot be read could hide a deny");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batch_job_whose_mappings_cannot_be_read_is_not_judged() {
    let server = TestServer::start("edges-batch-damaged").await;
    let iam = server.iam();
    let ctx = ctx();
    for user in ["dora-batch", "dora-parent"] {
        iam.create_user(&ctx, user, user_request("dora-secret-key")).await.unwrap();
        store_record(&server, &format!("config/iam/policydb/users/{user}.json"), b"{not json").await;
    }
    let snapshot = iam.store().batch_snapshot(&ctx).await;
    let own = BatchJobPrincipal { access_key: "dora-batch".into(), ..Default::default() };
    assert!(iam.batch_local_policies(&own, &get_object("dora-batch", "data", "x"), true, Some(&snapshot)).await.is_err());
    let derived = BatchJobPrincipal { access_key: "job".into(), parent_user: "dora-parent".into(), temp: true, ..Default::default() };
    assert!(iam.batch_local_policies(&derived, &get_object("job", "data", "x"), true, Some(&snapshot)).await.is_err());
}
