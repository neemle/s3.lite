use super::*;

/// Users, groups, mappings, a service account and a temporary credential, all stored.
pub async fn populate(iam: &Arc<IAMSys>) -> String {
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx, "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    for user in ["alice", "bob", "carol"] {
        iam.create_user(&ctx, user, user_request(&format!("{user}-secret-key"))).await.unwrap();
    }
    iam.set_user_status(&ctx, "carol", ACCOUNT_DISABLED).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice", "bob"])).await.unwrap();
    iam.add_users_to_group(&ctx, "ops", names(&["carol"])).await.unwrap();
    iam.policy_db_set(&ctx, key("alice", REG_USER, false), "read-data").await.unwrap();
    iam.policy_db_set(&ctx, key("devs", REG_USER, true), "write-data").await.unwrap();
    iam.policy_db_set(&ctx, key("cn=virtual", STS_USER, false), "read-data").await.unwrap();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), ..Default::default() }).await.unwrap();
    iam.policy_db_set(&ctx, key("bob", REG_USER, false), "write-data").await.unwrap();
    let _ = iam.new_service_account(&ctx, "rootaccesskey", Vec::new(), NewServiceAccountOpts { access_key: "rootsvc1".into(), secret_key: "rootsvc1-secret".into(), ..Default::default() }).await;
    let virtual_user = temporary_credentials("cn=virtual", &[]);
    iam.set_temp_user(&ctx, &virtual_user.access_key, virtual_user.clone(), "").await.unwrap();
    let temporary = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    temporary.access_key
}

/// What a node does to bring its cache up to date and to answer the questions of the administrators: all of it reads.
pub async fn reads(iam: &Arc<IAMSys>, temporary: &str) {
    let ctx = ctx();
    let _ = iam.load(&ctx, false).await;
    let _ = iam.load(&ctx, true).await;
    let sts_keys: Vec<String> = iam.store().rlock().iam_sts_accounts_map.keys().cloned().collect();
    for name in &sts_keys {
        let _ = iam.load_user_by_access_key(&ctx, name, STS_USER).await;
    }
    let _ = iam.set_user_status(&ctx, "", AccountStatus::from_static("weird")).await;
    let only_bob = PolicyEntitiesQuery { users: names(&["bob"]), groups: names(&["ops"]), policy: Vec::new() };
    let _ = iam.query_policy_entities(&ctx, only_bob).await;
    for (name, user_type) in [("alice", REG_USER), ("svcacct1", SVC_USER), (temporary, STS_USER), ("ghost", REG_USER), ("ghost", SVC_USER), ("ghost", STS_USER)] {
        let _ = iam.load_user_by_access_key(&ctx, name, user_type).await;
    }
    for name in ["alice", "ghost"] {
        let _ = iam.load_user_after_delete(&ctx, name).await;
    }
    for group in ["devs", "ghost"] {
        let _ = iam.load_group(&ctx, group).await;
    }
    for policy in ["read-data", "ghost"] {
        let _ = iam.load_policy(&ctx, policy).await;
    }
    for (name, user_type, is_group) in [("alice", REG_USER, false), ("devs", REG_USER, true), ("cn=virtual", STS_USER, false), ("ghost", REG_USER, false), ("ghost", REG_USER, true), ("ghost", STS_USER, false)] {
        let _ = iam.load_policy_mapping(&ctx, name, user_type, is_group).await;
    }
    for name in ["svcacct1", "ghost"] {
        let _ = iam.load_service_account(&ctx, name).await;
    }
    let _ = iam.list_users(&ctx).await;
    let _ = iam.list_groups(&ctx).await;
    let _ = iam.get_group_description("devs").await;
    let _ = iam.get_group_description("ghost").await;
    let _ = iam.get_user_info(&ctx, "alice").await;
    let _ = iam.get_user_info(&ctx, "ghost").await;
    let _ = iam.list_service_accounts(&ctx, "alice").await;
    let _ = iam.list_sts_accounts(&ctx, "alice").await;
    let _ = iam.list_all_access_keys(&ctx).await;
    let _ = iam.list_bucket_users(&ctx, "data").await;
    let _ = iam.list_policies(&ctx, "").await;
    let _ = iam.list_policy_docs(&ctx, "data").await;
    let _ = iam.policy_db_get("alice", &names(&["devs"])).await;
    let _ = iam.policy_db_get("ghost", &names(&["ghost"])).await;
    let _ = iam.current_policies("alice").await;
    let _ = iam.get_combined_policy(&names(&["read-data", "write-data", "ghost"])).await;
    let query = PolicyEntitiesQuery { users: names(&["alice", "ghost"]), groups: names(&["devs"]), policy: names(&["read-data"]) };
    let _ = iam.query_policy_entities(&ctx, query).await;
    let _ = iam.query_policy_entities(&ctx, PolicyEntitiesQuery::default()).await;
    for name in ["alice", "svcacct1", temporary, "ghost"] {
        let _ = iam.check_key(&ctx, name).await;
        let _ = iam.get_user(&ctx, name).await;
    }
    let _ = iam.get_service_account(&ctx, "svcacct1").await;
    let _ = iam.get_temporary_account(&ctx, temporary).await;
    let _ = iam.get_account_with_claims(&ctx, "svcacct1").await;
    let _ = iam.get_account_with_claims(&ctx, temporary).await;
    let _ = iam.get_stored_ldap_policy_mapping_keys(&ctx, false).await;
    for name in ["alice", "svcacct1", "ghost"] {
        let _ = iam.is_allowed(get_object(name, "data", "x")).await;
    }
    iam.notify_for_user(&ctx, "alice", false).await;
    iam.notify_for_group(&ctx, "devs").await;
}

/// What the administrators change, under names of the round.
pub async fn changes(iam: &Arc<IAMSys>, round: usize) {
    changes_in(iam, round, &ctx()).await;
}

/// The context of a change another site made `seconds` from now (negative: before).
pub(super) fn replicated_at(seconds: i64) -> Ctx {
    let at = if seconds >= 0 { Timestamp::now() + Duration::from_secs(seconds as u64) } else { Timestamp::now() - Duration::from_secs((-seconds) as u64) };
    ctx().with_value(IamReplicationAt(at))
}

/// The same changes again under the same names, as another site made them: older than what is stored, newer, after a deletion.
pub async fn replicated_changes(iam: &Arc<IAMSys>, round: usize, offsets: &[i64]) {
    changes(iam, round).await;
    for seconds in offsets.iter().copied() {
        changes_in(iam, round, &replicated_at(seconds)).await;
    }
}

/// A service account snapshot of another site, delivered twice, then deleted, then delivered again late.
pub async fn replicated_snapshots(iam: &Arc<IAMSys>, round: usize) {
    let (user, account) = (format!("ru{round}"), format!("rsa{round}"));
    let options = || NewServiceAccountOpts { access_key: account.clone(), secret_key: format!("{account}-secret-key"), name: "from-site-b".into(), ..Default::default() };
    let _ = iam.create_user(&ctx(), &user, user_request("churn-secret-key")).await;
    let fresh = replicated_at(5);
    for _ in 0..2 {
        let _ = iam.new_service_account(&fresh, &user, Vec::new(), options()).await;
    }
    let _ = iam.new_service_account(&replicated_at(-60), &user, Vec::new(), options()).await;
    let _ = iam.delete_service_account(&replicated_at(10), &account, false).await;
    let _ = iam.delete_service_account(&replicated_at(10), &account, false).await;
    let _ = iam.new_service_account(&replicated_at(8), &user, Vec::new(), options()).await;
}

/// The changes under the context of the caller.
pub async fn changes_in(iam: &Arc<IAMSys>, round: usize, ctx: &Ctx) {
    let (policy, user, other, group, account) = (format!("p{round}"), format!("u{round}"), format!("o{round}"), format!("g{round}"), format!("sa{round}"));
    let _ = iam.set_policy(ctx, &policy, policy_of(READ_DATA_POLICY)).await;
    let _ = iam.create_user(ctx, &user, user_request("churn-secret-key")).await;
    let _ = iam.create_user(ctx, &other, user_request("churn-secret-key")).await;
    let _ = iam.set_user_status(ctx, &user, ACCOUNT_DISABLED).await;
    let _ = iam.set_user_status(ctx, &user, ACCOUNT_ENABLED).await;
    let _ = iam.add_users_to_group(ctx, &group, vec![user.clone(), other.clone()]).await;
    let _ = iam.set_group_status(ctx, &group, false).await;
    let _ = iam.set_group_status(ctx, &group, true).await;
    let _ = iam.policy_db_set(ctx, key(&user, REG_USER, false), &policy).await;
    let _ = iam.policy_db_set(ctx, key(&group, REG_USER, true), &policy).await;
    let request = PolicyAssociationReq { user: other.clone(), policies: vec!["read-data".into()], ..Default::default() };
    let _ = iam.policy_db_update_builtin(ctx, true, request.clone()).await;
    let _ = iam.policy_db_update_builtin(ctx, false, request).await;
    let group_request = PolicyAssociationReq { group: group.clone(), policies: vec![policy.clone()], ..Default::default() };
    let _ = iam.policy_db_update_builtin(ctx, true, group_request.clone()).await;
    let _ = iam.policy_db_update_builtin(ctx, false, group_request).await;
    let options = NewServiceAccountOpts { access_key: account.clone(), secret_key: format!("{account}-secret-key"), ..Default::default() };
    let _ = iam.new_service_account(ctx, &user, Vec::new(), options).await;
    let _ = iam.update_service_account(ctx, &account, UpdateServiceAccountOpts { description: "edited".into(), ..Default::default() }).await;
    let _ = iam.update_service_account(ctx, &account, UpdateServiceAccountOpts { secret_key: "another-secret-key".into(), status: "off".into(), ..Default::default() }).await;
    let temporary = temporary_credentials(&user, &[]);
    let _ = iam.set_temp_user(ctx, &temporary.access_key, temporary.clone(), "").await;
    let typed = temporary_credentials(&user, &[("tokenRevokeType", serde_json::json!("typed"))]);
    let _ = iam.set_temp_user(ctx, &typed.access_key, typed.clone(), "").await;
    let _ = iam.revoke_tokens(ctx, &user, "typed").await;
    let _ = iam.revoke_tokens(ctx, &user, "").await;
    let _ = iam.revoke_tokens(ctx, &user, "sts").await;
    // what is made, mapped and grouped after the revocation of its parent
    let _ = iam.load_policy_mapping(ctx, &user, REG_USER, false).await;
    let _ = iam.get_group_description(&group).await;
    let late = NewServiceAccountOpts { access_key: format!("{account}-late"), secret_key: format!("{account}-late-secret"), expiration: Some(Timestamp::now() + Duration::from_secs(3600)), ..Default::default() };
    let _ = iam.new_service_account(ctx, &user, Vec::new(), late).await;
    let _ = iam.remove_users_from_group(ctx, &group, vec![other.clone()]).await;
    let _ = iam.delete_service_account(ctx, &account, true).await;
    let _ = iam.delete_user(ctx, &other, true).await;
    let _ = iam.remove_users_from_group(ctx, &group, vec![user.clone()]).await;
    let _ = iam.remove_users_from_group(ctx, &group, Vec::new()).await;
    let _ = iam.store().delete_users(ctx, vec![user.clone(), other.clone()]).await;
    let _ = iam.delete_user(ctx, &user, true).await;
    // what is made below a parent that is gone
    let orphan = temporary_credentials(&user, &[]);
    let _ = iam.set_temp_user(ctx, &orphan.access_key, orphan.clone(), "").await;
    let _ = iam.new_service_account(ctx, &user, Vec::new(), NewServiceAccountOpts { access_key: format!("{account}-orphan"), secret_key: format!("{account}-orphan-secret"), ..Default::default() }).await;
    let _ = iam.delete_policy(ctx, &policy, true).await;
}
