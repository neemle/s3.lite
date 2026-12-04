//! The edges of the IAM changes a site applies when a peer sends them: changes without a time, a site that uses an LDAP
//! directory (its users and groups are not made here, policy mappings and sessions are resolved against the directory), and
//! changes the IAM system refuses.
use super::world_tests::*;
use crate::internal::config::identity::ldap;
use crate::{IamGroupSnapshot, LDAP_USERS_SYS_TYPE, STS_USER, admin_types};
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots as _;
use s3lite_testkit::ldap_server::fake::Server;
use s3lite_testkit::ldap_server::standard_directory::{self as directory, ALICE, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_time::Timestamp;

fn later() -> Timestamp {
    Timestamp::now() + chrono::Duration::hours(1)
}

fn user_change(access_key: &str, secret_key: &str, status: &str) -> admin_types::SRIAMUser {
    admin_types::SRIAMUser { access_key: access_key.into(), is_delete_req: false, user_req: Some(admin_types::AddOrUpdateUserReq { secret_key: secret_key.into(), status: status.to_string().into(), ..Default::default() }) }
}

/// This site works with the directory at `address`.
fn use_directory(world: &World, address: &str) {
    let mut config = ldap::Config::default();
    config.ldap.enabled = true;
    config.ldap.server_addr = address.into();
    config.ldap.server_insecure = true;
    config.ldap.lookup_bind_dn = SVC_DN.into();
    config.ldap.lookup_bind_password = SVC_PW.into();
    config.ldap.user_dn_search_base_dist_name = PEOPLE.into();
    config.ldap.user_dn_search_filter = "(uid=%s)".into();
    config.ldap.group_search_base_dist_name = GROUPS.into();
    config.ldap.group_search_filter = "(&(objectClass=groupOfNames)(member=%d))".into();
    assert!(config.ldap.ensure_valid().is_ok(), "the directory of the test is a valid one");
    *world.iam.ldap_config.write() = config;
    world.iam.set_users_sys_type(LDAP_USERS_SYS_TYPE.to_string());
}

fn mapping(name: &str, is_group: bool, policy: &str) -> admin_types::SRPolicyMapping {
    admin_types::SRPolicyMapping { user_or_group: name.into(), is_group, user_type: STS_USER as i32, policy: policy.into(), ..Default::default() }
}

fn mapped(world: &World, name: &str, is_group: bool) -> String {
    world.site.deps().iam.store().rlock().cached_mapped_policy(name, STS_USER, is_group).0.policies
}

#[tokio::test]
async fn changes_without_a_time_are_applied_even_where_the_site_holds_newer_state() {
    let (world, _peer) = world_with_peer().await;
    let ctx = Ctx::background();
    let site = &world.site;

    // a user: the time of the change is not known, so it cannot be told stale
    site.peer_iam_user_change_handler(Some(user_change("bob", "bob-secret-key", "enabled")), Timestamp::default()).await.unwrap();
    assert_eq!(world.iam.get_user_info(&ctx, "bob").await.unwrap().status.to_string(), "enabled");
    // a user whose secret is not sent, with no status either, is created from nothing and fails
    assert!(site.peer_iam_user_change_handler(Some(user_change("carol", "", "")), later()).await.is_err());
    // a user made with a secret and no status
    site.peer_iam_user_change_handler(Some(user_change("dave", "dave-secret-key", "")), later()).await.unwrap();
    assert!(world.iam.get_user_info(&ctx, "dave").await.is_ok());

    // a group whose change carries no time is made
    let group = |is_remove: bool, members: Vec<String>| admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: "devs".into(), members, status: admin_types::GROUP_ENABLED, is_remove } };
    site.peer_group_info_change_handler(Some(group(false, vec!["bob".into()])), Timestamp::default()).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().members, vec!["bob".to_string()]);
    // a group deleted as a whole is not held back by the group the site has: once it has no members it is gone
    site.peer_group_info_change_handler(Some(group(true, vec!["bob".into()])), later()).await.unwrap();
    site.peer_group_info_change_handler(Some(group(true, Vec::new())), later()).await.unwrap();
    assert!(world.iam.get_group_description("devs").await.is_err(), "the group is deleted");
    // members taken out of a group that is not there are of no consequence, a change the drives refuse is reported
    site.peer_group_info_change_handler(Some(group(true, vec!["bob".into()])), later()).await.unwrap();
    world.objects.fail("put");
    assert!(site.peer_group_info_change_handler(Some(group(false, vec!["bob".into()])), later()).await.is_err());
    world.objects.heal("put");
    assert!(world.iam.get_group_description("devs").await.is_err(), "the refused change left no group behind");

    // a service account without a key of its own is given one here, and a secret with no key to go with it is refused
    let keyless = admin_types::SRSvcAccCreate { parent: "bob".into(), secret_key: "bob-svc-secret-key".into(), status: "on".into(), ..Default::default() };
    assert!(site.peer_svc_acc_change_handler(Some(admin_types::SRSvcAccChange { create: Some(keyless), ..Default::default() }), later()).await.is_err());
    let create = admin_types::SRSvcAccCreate { parent: "bob".into(), status: "on".into(), ..Default::default() };
    site.peer_svc_acc_change_handler(Some(admin_types::SRSvcAccChange { create: Some(create), ..Default::default() }), later()).await.unwrap();
    assert_eq!(world.iam.list_service_accounts(&ctx, "bob").await.unwrap().len(), 1);
    // one with a key of its own and no time is made as it is
    let keyed = admin_types::SRSvcAccCreate { parent: "bob".into(), access_key: "bob-keyed-svc".into(), secret_key: "bob-keyed-secret-key".into(), status: "on".into(), ..Default::default() };
    site.peer_svc_acc_change_handler(Some(admin_types::SRSvcAccChange { create: Some(keyed), ..Default::default() }), Timestamp::default()).await.unwrap();
    assert!(world.iam.get_service_account(&ctx, "bob-keyed-svc").await.is_ok());
}

#[tokio::test]
async fn the_status_of_a_group_is_set_only_for_a_change_that_is_not_a_snapshot() {
    let (world, _peer) = world_with_peer().await;
    world.seed_iam().await;
    let ctx = Ctx::background();
    let status_only = admin_types::GroupAddRemove { group: "devs".into(), members: Vec::new(), status: admin_types::GROUP_DISABLED, is_remove: false };
    world.site.apply_group_change(&ctx, &status_only).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().status, admin_types::GROUP_DISABLED.to_string(), "the status of the group is set");

    // a status for a group that is not there is refused, but inside a snapshot the very same request is the whole group: made empty
    let ghosts = admin_types::GroupAddRemove { group: "ghosts".into(), members: Vec::new(), status: admin_types::GROUP_ENABLED, is_remove: false };
    world.site.apply_group_change(&ctx, &ghosts).await.unwrap_err();
    world.site.apply_group_change(&ctx.with_value(IamGroupSnapshot), &ghosts).await.unwrap();
    assert!(world.iam.get_group_description("ghosts").await.unwrap().members.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_with_a_directory_makes_no_users_or_groups_of_its_own() {
    let (world, _peer) = world_with_peer().await;
    let server = Server::dir(directory::standard());
    use_directory(&world, &server.addr());
    let refused = world.site.peer_iam_user_change_handler(Some(user_change("bob", "bob-secret-key", "enabled")), later()).await.unwrap_err();
    assert!(refused.to_string().to_lowercase().contains("not allowed"), "{refused}");
    let group = admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: "devs".into(), members: vec!["bob".into()], status: admin_types::GROUP_ENABLED, is_remove: false } };
    let refused = world.site.peer_group_info_change_handler(Some(group), later()).await.unwrap_err();
    assert!(refused.to_string().to_lowercase().contains("not allowed"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_mapping_of_a_directory_entity_is_stored_under_its_distinguished_name() {
    let (world, _peer) = world_with_peer().await;
    world.iam.set_policy(&Ctx::background(), "readers", reader_policy()).await.unwrap();
    let server = Server::dir(directory::standard());
    use_directory(&world, &server.addr());
    let site = &world.site;

    site.peer_policy_mapping_handler(Some(mapping("alice", false, "readers")), later()).await.unwrap();
    assert_eq!(mapped(&world, ALICE, false), "readers", "the user is stored under the name the directory knows her by");
    let admins = format!("cn=admins,{GROUPS}");
    site.peer_policy_mapping_handler(Some(mapping(&admins, true, "readers")), later()).await.unwrap();
    assert_eq!(mapped(&world, &admins, true), "readers");

    // a regular user is not asked of the directory: the name stays as it came
    let regular = admin_types::SRPolicyMapping { user_type: crate::REG_USER as i32, ..mapping("carol", false, "readers") };
    site.peer_policy_mapping_handler(Some(regular), later()).await.unwrap();
    assert_eq!(world.site.deps().iam.store().rlock().cached_mapped_policy("carol", crate::REG_USER, false).0.policies, "readers");

    let missing_user = site.peer_policy_mapping_handler(Some(mapping("nobody", false, "readers")), later()).await.unwrap_err();
    assert!(missing_user.to_string().to_lowercase().contains("no such user") || missing_user.to_string().to_lowercase().contains("does not exist"), "{missing_user}");
    let missing_group = site.peer_policy_mapping_handler(Some(mapping(&format!("cn=nobody,{GROUPS}"), true, "readers")), later()).await.unwrap_err();
    assert!(missing_group.to_string().to_lowercase().contains("group"), "{missing_group}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_mapping_is_stored_under_the_name_it_came_with_when_the_directory_cannot_be_asked() {
    let (world, _peer) = world_with_peer().await;
    world.iam.set_policy(&Ctx::background(), "readers", reader_policy()).await.unwrap();
    // a directory that is not there any more: nothing listens at the address
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    use_directory_offline(&world, &closed);
    world.site.peer_policy_mapping_handler(Some(mapping("alice", false, "readers")), later()).await.unwrap();
    assert_eq!(mapped(&world, "alice", false), "readers");
    world.site.peer_policy_mapping_handler(Some(mapping("admins", true, "readers")), later()).await.unwrap();
    assert_eq!(mapped(&world, "admins", true), "readers");
}

/// The same settings as `use_directory`, for a directory that cannot be reached (so they cannot be checked online).
fn use_directory_offline(world: &World, address: &str) {
    let server = Server::dir(directory::standard());
    use_directory(world, &server.addr());
    world.iam.ldap_config.write().ldap.server_addr = address.into();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_of_a_directory_user_takes_the_groups_the_directory_gives() {
    let (world, _peer) = world_with_peer().await;
    world.iam.set_policy(&Ctx::background(), "readers", reader_policy()).await.unwrap();
    let server = Server::dir(directory::standard());
    use_directory(&world, &server.addr());
    let secret = crate::get_token_signing_key(&crate::AuthCtx::of(world.app)).unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!((Timestamp::now() + chrono::Duration::hours(1)).unix()));
    claims.insert(crate::LDAP_USER_N.into(), serde_json::json!("alice"));
    let session = crate::internal::auth::get_new_credentials_with_metadata(&mut claims, &secret).unwrap();
    let change = admin_types::SRSTSCredential { access_key: session.access_key.clone(), secret_key: session.secret_key.clone(), session_token: session.session_token.clone(), parent_user: ALICE.into(), parent_policy_mapping: "readers".into() };
    world.site.peer_sts_acc_handler(Some(change), later()).await.unwrap();
    let (stored, _) = world.iam.get_temp_account(&Ctx::background(), &session.access_key).await.unwrap();
    assert!(stored.credentials.groups.iter().any(|group| group.contains("cn=admins")), "{:?}", stored.credentials.groups);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_the_site_cannot_keep_is_refused_and_one_without_a_time_is_not_held_back() {
    let (world, _peer) = world_with_peer().await;
    let secret = crate::get_token_signing_key(&crate::AuthCtx::of(world.app)).unwrap();
    let session = || {
        let mut claims = serde_json::Map::new();
        claims.insert("exp".into(), serde_json::json!((Timestamp::now() + chrono::Duration::hours(1)).unix()));
        crate::internal::auth::get_new_credentials_with_metadata(&mut claims, &secret).unwrap()
    };
    let change = |session: &crate::internal::auth::Credentials, mapping: &str| admin_types::SRSTSCredential { access_key: session.access_key.clone(), secret_key: session.secret_key.clone(), session_token: session.session_token.clone(), parent_user: "bob".into(), parent_policy_mapping: mapping.into() };
    // its parent policy is not a policy of this site
    let first = session();
    let error = world.site.peer_sts_acc_handler(Some(change(&first, "no-such-policy")), later()).await.unwrap_err();
    assert!(error.to_string().contains("unable to save STS credential"), "{error}");
    // without a time the change is applied whatever this site holds
    world.iam.set_policy(&Ctx::background(), "readers", reader_policy()).await.unwrap();
    world.site.peer_sts_acc_handler(Some(change(&first, "readers")), Timestamp::default()).await.unwrap();
    assert!(world.iam.get_temp_account(&Ctx::background(), &first.access_key).await.is_ok());
}
