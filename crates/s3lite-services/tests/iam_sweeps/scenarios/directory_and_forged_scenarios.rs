use super::*;

pub(super) const DEVS: &str = "cn=devs,ou=groups,dc=example,dc=org";

/// Mappings of a directory user and group and the temporary credentials of directory users (a node whose users are in LDAP).
pub async fn populate_directory(iam: &Arc<IAMSys>) -> Vec<String> {
    use s3lite_testkit::ldap_server::standard_directory::{ALICE, BOB};
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    let attach = |user: &str, group: &str| PolicyAssociationReq { policies: vec!["read-data".to_string()], user: user.to_string(), group: group.to_string(), ..Default::default() };
    iam.policy_db_update_ldap(&ctx, true, attach("alice", "")).await.unwrap();
    iam.policy_db_update_ldap(&ctx, true, attach("", DEVS)).await.unwrap();
    iam.policy_db_update_ldap(&ctx, true, attach("bob", "")).await.unwrap();
    iam.policy_db_update_ldap(&ctx, true, attach("", "cn=admins,ou=groups,dc=example,dc=org")).await.unwrap();
    let mut keys = Vec::new();
    for credentials in [
        temporary_credentials(ALICE, &[("ldapActualUser", serde_json::json!("alice")), ("ldapUser", serde_json::json!(ALICE))]),
        temporary_credentials(BOB, &[("ldapUser", serde_json::json!(BOB))]),
        temporary_credentials("openid-user", &[("sub", serde_json::json!("subject-1")), ("roleArn", serde_json::json!("arn:aws:iam:::role/idp.example"))]),
    ] {
        let _ = iam.set_temp_user(&ctx, &credentials.access_key, credentials.clone(), "").await;
        keys.push(credentials.access_key);
    }
    keys
}

/// What a node over a directory does for its administrators and its users.
pub async fn directory_reads(iam: &Arc<IAMSys>, temporaries: &[String]) {
    use s3lite_testkit::ldap_server::standard_directory::{ALICE, BOB};
    let ctx = ctx();
    {
        // a mapping of a directory user that an older release stored among the mappings of the built-in users, and one
        // the cache has not loaded yet
        let store = iam.store();
        let cache = store.iam_storage_api.cache_lock().clone();
        let cache = cache.read();
        cache.iam_user_policy_map.insert(BOB.to_string(), new_mapped_policy("read-data"));
        cache.iam_user_policy_map.insert("plain-user".to_string(), new_mapped_policy("read-data"));
        cache.iam_sts_policy_map.insert("plain-sts".to_string(), new_mapped_policy("read-data"));
        cache.iam_group_policy_map.insert("plain-group".to_string(), new_mapped_policy("read-data"));
        cache.iam_sts_policy_map.remove(ALICE);
    }
    for user in [ALICE, BOB] {
        let _ = iam.get_user_info(&ctx, user).await;
    }
    let _ = iam.load(&ctx, false).await;
    let _ = iam.load(&ctx, true).await;
    let _ = iam.list_ldap_users(&ctx).await;
    let query = PolicyEntitiesQuery { users: names(&[ALICE, BOB, "uid=ghost,ou=people,dc=example,dc=org"]), groups: names(&[DEVS, "cn=ghost,ou=groups,dc=example,dc=org"]), policy: names(&["read-data"]) };
    let _ = iam.query_ldap_policy_entities(&ctx, query).await;
    let _ = iam.query_ldap_policy_entities(&ctx, PolicyEntitiesQuery::default()).await;
    let _ = iam.query_policy_entities(&ctx, PolicyEntitiesQuery::default()).await;
    let only_devs = PolicyEntitiesQuery { users: names(&[BOB]), groups: names(&[DEVS]), policy: Vec::new() };
    let only_alice = PolicyEntitiesQuery { users: names(&[ALICE]), groups: Vec::new(), policy: Vec::new() };
    let _ = iam.query_ldap_policy_entities(&ctx, only_alice).await;
    let _ = iam.query_ldap_policy_entities(&ctx, only_devs).await;
    for user in [ALICE, BOB, "uid=ghost,ou=people,dc=example,dc=org", "openid-user"] {
        let _ = iam.get_user_info(&ctx, user).await;
    }
    let _ = iam.list_groups(&ctx).await;
    let _ = iam.get_group_description(DEVS).await;
    let _ = iam.get_group_description("cn=ghost,ou=groups,dc=example,dc=org").await;
    let _ = iam.policy_db_get(ALICE, &names(&[DEVS])).await;
    let _ = iam.get_stored_ldap_policy_mapping_keys(&ctx, false).await;
    let _ = iam.get_stored_ldap_policy_mapping_keys(&ctx, true).await;
    for key in temporaries {
        let _ = iam.load_user_by_access_key(&ctx, key, STS_USER).await;
        let _ = iam.check_key(&ctx, key).await;
        let _ = iam.get_temporary_account(&ctx, key).await;
    }
    let _ = iam.list_sts_accounts(&ctx, ALICE).await;
    let _ = iam.list_all_access_keys(&ctx).await;
    let _ = iam.load_policy_mapping(&ctx, ALICE, STS_USER, false).await;
    let _ = iam.load_policy_mapping(&ctx, "alice", REG_USER, false).await;
    let _ = iam.load_policy_mapping(&ctx, DEVS, REG_USER, true).await;
    let _ = iam.load_group(&ctx, DEVS).await;
    iam.update_group_memberships_for_ldap(&ctx).await;
    iam.purge_expired_credentials_for_ldap(&ctx).await;
    let _ = iam.revoke_tokens(&ctx, ALICE, "").await;
}

/// The configuration line of the identity provider that reads the standard directory served at `address`.
pub fn directory_config_line(address: &str) -> String {
    use s3lite_testkit::ldap_server::standard_directory::{GROUPS, PEOPLE, SVC_DN, SVC_PW};
    format!(
        "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW}          user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"(&(objectClass=groupOfNames)(member=%d))\""
    )
}

/// Records of the identities as a foreign tool, a crash or the clock leave them: a token nobody can read, no access key in
/// the record, an expired temporary credential, tombstones; stored below every kind of identity, then read in every way.
pub async fn forged_records(iam: &Arc<IAMSys>, round: usize) {
    let ctx = ctx();
    let store = iam.store();
    let past = Timestamp::now() - Duration::from_secs(3600);
    let future = Timestamp::now() + Duration::from_secs(3600);
    for (kind, user_type) in [("reg", REG_USER), ("svc", SVC_USER), ("sts", STS_USER)] {
        let base = |name: &str| auth::Credentials { access_key: name.to_string(), secret_key: format!("{name}-secret-key"), parent_user: "alice".to_string(), status: auth::ACCOUNT_ON.to_string(), ..Default::default() };
        let name = |what: &str| format!("{kind}-{what}-{round}");
        let mut records: Vec<(String, UserIdentity)> = Vec::new();
        let mut unreadable = base(&name("token"));
        unreadable.session_token = "not-a-token".to_string();
        unreadable.expiration = future.clone();
        records.push((name("token"), UserIdentity { credentials: unreadable, updated_at: past.clone(), ..Default::default() }));
        let mut anonymous = base("");
        anonymous.parent_user = String::new();
        records.push((name("noname"), UserIdentity { credentials: anonymous, updated_at: past.clone(), ..Default::default() }));
        let mut expired = base(&name("expired"));
        expired.expiration = past.clone();
        records.push((name("expired"), UserIdentity { credentials: expired.clone(), updated_at: past.clone(), expires_at: past.clone(), ..Default::default() }));
        records.push((name("gone"), UserIdentity { credentials: expired.clone(), deleted: true, updated_at: past.clone(), expires_at: past.clone(), ..Default::default() }));
        records.push((name("tomb"), UserIdentity { credentials: base(&name("tomb")), deleted: true, updated_at: past.clone(), ..Default::default() }));
        for (record_name, record) in records {
            let _ = store.iam_storage_api.save_iam_config(&ctx, &record, &get_user_identity_path(&record_name, user_type), Vec::new()).await;
            let _ = iam.load_user_by_access_key(&ctx, &record_name, user_type).await;
            let _ = iam.check_key(&ctx, &record_name).await;
            let _ = iam.set_temp_user(&ctx, &record_name, temporary_credentials("alice", &[]), "").await;
            let _ = iam.update_service_account(&ctx, &record_name, UpdateServiceAccountOpts { description: "edited".into(), ..Default::default() }).await;
            let _ = iam.set_user_status(&ctx, &record_name, ACCOUNT_DISABLED).await;
        }
    }
    // the mapping of a user that was deleted, written by a node that did not know it
    let ghost = format!("mapped-ghost-{round}");
    let _ = iam.create_user(&ctx, &ghost, user_request("ghost-secret-key")).await;
    let _ = iam.delete_user(&ctx, &ghost, true).await;
    let old = MappedPolicy { version: 1, policies: "read-data".to_string(), updated_at: past.clone(), ..Default::default() };
    let _ = store.iam_storage_api.save_iam_config(&ctx, &old, &get_mapped_policy_path(&ghost, REG_USER, false), Vec::new()).await;
    let _ = iam.load_policy_mapping(&ctx, &ghost, REG_USER, false).await;
    let _ = iam.load(&ctx, false).await;
}

/// The records of expired temporary credentials, stored under keys of credentials that are not stored (one that is expired and
/// live, one that is a tombstone of an expired one, one that is a tombstone without an expiry): the paths of the records.
pub async fn forge_expired(iam: &Arc<IAMSys>, round: usize) -> Vec<(String, String)> {
    let ctx = ctx();
    let store = iam.store();
    let past = Timestamp::now() - Duration::from_secs(3600);
    let mut forged = Vec::new();
    for (deleted, expires_at) in [(false, past.clone()), (true, past.clone()), (true, Timestamp::default())] {
        let fresh = temporary_credentials("alice", &[("round", serde_json::json!(round))]);
        let mut expired = fresh.clone();
        expired.expiration = past.clone();
        let record = UserIdentity { credentials: expired, deleted, updated_at: past.clone(), expires_at, ..Default::default() };
        let path = get_user_identity_path(&fresh.access_key, STS_USER);
        let _ = store.iam_storage_api.save_iam_config(&ctx, &record, &path, Vec::new()).await;
        forged.push((fresh.access_key, path));
    }
    forged
}

/// What reads the expired records: the lookup of the key and the load of the store, which remove them.
pub async fn read_expired(iam: &Arc<IAMSys>, forged: &[(String, String)]) {
    let ctx = ctx();
    for (key, _) in forged {
        let _ = iam.load_user_by_access_key(&ctx, key, STS_USER).await;
    }
    let _ = iam.load(&ctx, false).await;
}

/// Expired temporary credentials stored under the key of a credential that is stored again, and tombstones of the expired.
pub async fn expired_identities(iam: &Arc<IAMSys>, round: usize) {
    let forged = forge_expired(iam, round).await;
    for (key, _) in &forged {
        let fresh = temporary_credentials("alice", &[("round", serde_json::json!(round))]);
        let _ = iam.set_temp_user(&ctx(), key, fresh, "").await;
    }
    read_expired(iam, &forged).await;
}

/// The removal of the expired records through the storage of the system, with and without the state that stops it after the first
/// failure.
pub async fn expire_directly(iam: &Arc<IAMSys>, round: usize) {
    let store = iam.store();
    let auth = store.auth;
    let forged = forge_expired(iam, round).await;
    let state = with_iam_expiration_cleanup(&ctx());
    for (_, path) in &forged {
        best_effort_iam_expiration(&auth, &ctx(), &*store.iam_storage_api, path).await;
        best_effort_iam_expiration(&auth, &state, &*store.iam_storage_api, path).await;
    }
}
