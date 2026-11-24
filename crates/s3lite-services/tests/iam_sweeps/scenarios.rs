//! The scenarios the IAM sweeps run: a populated identity store, the reads of a node and the changes of the administrators.
//! Shared by the test binaries that sweep failures over the storage of IAM (`#[path]` modules, one copy of the code).
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED, AccountStatus, AddOrUpdateUserReq, PolicyAssociationReq, PolicyEntitiesQuery};
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{IAMUserType, MappedPolicy, UserIdentity, new_mapped_policy, get_mapped_policy_path, get_user_identity_path};
use std::sync::Arc;
use std::time::Duration;

const ROOT_SECRET_KEY: &str = "rootsecretkey1234";
const READ_DATA_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::data","arn:aws:s3:::data/*"]}]}"#;
const WRITE_DATA_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::data/*"]}]}"#;

fn ctx() -> Ctx {
    Ctx::background()
}

fn policy_of(document: &str) -> policy::Policy {
    policy::parse_config(std::io::Cursor::new(document.as_bytes().to_vec())).expect("policy document")
}

fn user_request(secret_key: &str) -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { secret_key: secret_key.to_string(), policy: String::new(), status: ACCOUNT_ENABLED }
}

fn get_object(account: &str, bucket: &str, object: &str) -> policy::Args {
    let action = policy::Action::from(policy::GET_OBJECT_ACTION);
    policy::Args { account_name: account.to_string(), action: action.clone(), original_action: action, bucket_name: bucket.to_string(), object_name: object.to_string(), ..Default::default() }
}

/// A temporary credential of `parent` valid for an hour, signed with the secret key of the root user.
pub fn temporary_credentials(parent: &str, extra: &[(&str, serde_json::Value)]) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    for (name, value) in extra {
        claims.insert(name.to_string(), value.clone());
    }
    let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    credentials.parent_user = parent.to_string();
    credentials
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn key(name: &str, user_type: IAMUserType, is_group: bool) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type, is_group }
}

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
fn replicated_at(seconds: i64) -> Ctx {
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


const DEVS: &str = "cn=devs,ou=groups,dc=example,dc=org";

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
