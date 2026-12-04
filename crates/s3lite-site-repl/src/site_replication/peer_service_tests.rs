//! The IAM changes a site applies when a peer sends them: users, groups, service accounts, policy mappings and STS credentials.
use super::world_tests::*;
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn later() -> Timestamp {
    Timestamp::now() + chrono::Duration::hours(1)
}

fn earlier() -> Timestamp {
    Timestamp::now() - chrono::Duration::hours(1)
}

fn user_change(access_key: &str, secret_key: &str, status: &str) -> admin_types::SRIAMUser {
    admin_types::SRIAMUser { access_key: access_key.into(), is_delete_req: false, user_req: Some(admin_types::AddOrUpdateUserReq { secret_key: secret_key.into(), status: status.to_string().into(), ..Default::default() }) }
}

async fn user_status(world: &World, access_key: &str) -> Option<String> {
    world.iam.get_user_info(&Ctx::background(), access_key).await.ok().map(|info| info.status.to_string())
}

#[tokio::test]
async fn a_user_a_peer_sends_is_created_changed_and_deleted_unless_the_site_holds_a_newer_one() {
    let world = World::new().await;
    let site = &world.site;
    assert!(site.peer_iam_user_change_handler(None, later()).await.is_err(), "a change without content is refused");
    let mut no_request = user_change("bob", "", "");
    no_request.user_req = None;
    assert!(site.peer_iam_user_change_handler(Some(no_request), later()).await.is_err(), "a user change without a request is refused");

    site.peer_iam_user_change_handler(Some(user_change("bob", "bob-secret-key", "enabled")), later()).await.unwrap();
    assert_eq!(user_status(&world, "bob").await.as_deref(), Some("enabled"));

    site.peer_iam_user_change_handler(Some(user_change("bob", "", "disabled")), earlier()).await.unwrap();
    assert_eq!(user_status(&world, "bob").await.as_deref(), Some("enabled"), "an older change is skipped");
    site.peer_iam_user_change_handler(Some(user_change("bob", "", "disabled")), later()).await.unwrap();
    assert_eq!(user_status(&world, "bob").await.as_deref(), Some("disabled"), "a status without a secret changes the status only");

    let delete = admin_types::SRIAMUser { access_key: "bob".into(), is_delete_req: true, user_req: None };
    site.peer_iam_user_change_handler(Some(delete.clone()), earlier()).await.unwrap();
    assert_eq!(user_status(&world, "bob").await.as_deref(), Some("disabled"), "an older deletion is skipped");
    site.peer_iam_user_change_handler(Some(delete.clone()), later()).await.unwrap();
    assert_eq!(user_status(&world, "bob").await, None);
    site.peer_iam_user_change_handler(Some(delete), later()).await.unwrap();
}

#[tokio::test]
async fn a_group_a_peer_sends_gets_its_members_and_status_unless_the_site_holds_a_newer_one() {
    let world = World::new().await;
    let site = &world.site;
    let ctx = Ctx::background();
    for name in ["alice", "carol"] {
        let request = admin_types::AddOrUpdateUserReq { secret_key: format!("{name}-secret-key"), status: "enabled".to_string().into(), ..Default::default() };
        world.iam.create_user(&ctx, name, request).await.unwrap();
    }
    let change = |members: &[&str], status: admin_types::GroupStatus, is_remove: bool| admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: "devs".into(), members: members.iter().map(|member| member.to_string()).collect(), status, is_remove } };
    assert!(site.peer_group_info_change_handler(None, later()).await.is_err());

    site.peer_group_info_change_handler(Some(change(&["alice", "carol"], admin_types::GROUP_ENABLED, false)), later()).await.unwrap();
    let group = world.iam.get_group_description("devs").await.unwrap();
    assert_eq!((group.members.len(), group.status.as_str()), (2, "enabled"));

    site.peer_group_info_change_handler(Some(change(&["alice"], admin_types::GROUP_ENABLED, true)), later()).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().members, vec!["carol".to_string()]);
    site.peer_group_info_change_handler(Some(change(&[], admin_types::GROUP_DISABLED, false)), later()).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().status, "disabled", "a status without members changes the status only");
    site.peer_group_info_change_handler(Some(change(&["alice"], admin_types::GROUP_ENABLED, false)), earlier()).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().members, vec!["carol".to_string()], "an older change is skipped");
    site.peer_group_info_change_handler(Some(change(&["alice"], Default::default(), false)), later()).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().members.len(), 2, "members are added without a status");

    let all_members = ["alice", "carol"];
    site.peer_group_info_change_handler(Some(change(&all_members, admin_types::GROUP_ENABLED, true)), later()).await.unwrap();
    assert!(world.iam.get_group_description("devs").await.unwrap().members.is_empty(), "every member is removed");
    site.peer_group_info_change_handler(Some(change(&["alice"], admin_types::GROUP_ENABLED, true)), later()).await.unwrap();
}

fn account(access_key: &str) -> admin_types::SRSvcAccCreate {
    admin_types::SRSvcAccCreate { parent: "bob".into(), access_key: access_key.into(), secret_key: format!("{access_key}-secret-key"), status: "on".into(), name: "backup".into(), description: "nightly".into(), ..Default::default() }
}

#[tokio::test]
async fn a_service_account_a_peer_sends_is_created_updated_and_deleted_unless_the_site_holds_a_newer_one() {
    let world = World::new().await;
    let site = &world.site;
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "bob-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&ctx, "bob", request).await.unwrap();
    let change = |create: Option<admin_types::SRSvcAccCreate>, update: Option<admin_types::SRSvcAccUpdate>, delete: Option<admin_types::SRSvcAccDelete>| Some(admin_types::SRSvcAccChange { create, update, delete });
    assert!(site.peer_svc_acc_change_handler(None, later()).await.is_err());
    site.peer_svc_acc_change_handler(change(None, None, None), later()).await.unwrap();

    let mut with_policy = account("bob-svc");
    with_policy.session_policy = serde_json::to_vec(&reader_policy()).unwrap();
    site.peer_svc_acc_change_handler(change(Some(with_policy), None, None), later()).await.unwrap();
    let (created, _) = world.iam.get_service_account(&ctx, "bob-svc").await.unwrap();
    assert_eq!((created.parent_user.as_str(), created.name.as_str(), created.description.as_str()), ("bob", "backup", "nightly"));

    let mut stale = account("bob-svc");
    stale.name = "stale".into();
    site.peer_svc_acc_change_handler(change(Some(stale), None, None), earlier()).await.unwrap();
    assert_eq!(world.iam.get_service_account(&ctx, "bob-svc").await.unwrap().0.name, "backup", "an older creation is skipped");
    let mut garbled = account("bob-other");
    garbled.session_policy = b"{not a policy".to_vec();
    assert!(site.peer_svc_acc_change_handler(change(Some(garbled), None, None), later()).await.is_err(), "a session policy that does not parse is refused");

    let update = |name: &str| admin_types::SRSvcAccUpdate { access_key: "bob-svc".into(), name: name.into(), description: "weekly".into(), status: "on".into(), ..Default::default() };
    site.peer_svc_acc_change_handler(change(None, Some(update("renamed")), None), later()).await.unwrap();
    assert_eq!(world.iam.get_service_account(&ctx, "bob-svc").await.unwrap().0.name, "renamed");
    site.peer_svc_acc_change_handler(change(None, Some(update("stale")), None), earlier()).await.unwrap();
    assert_eq!(world.iam.get_service_account(&ctx, "bob-svc").await.unwrap().0.name, "renamed", "an older update is skipped");
    let mut garbled = update("garbled");
    garbled.session_policy = b"{not a policy".to_vec();
    assert!(site.peer_svc_acc_change_handler(change(None, Some(garbled), None), later()).await.is_err());

    let delete = admin_types::SRSvcAccDelete { access_key: "bob-svc".into(), ..Default::default() };
    site.peer_svc_acc_change_handler(change(None, None, Some(delete.clone())), earlier()).await.unwrap();
    assert!(world.iam.get_service_account(&ctx, "bob-svc").await.is_ok(), "an older deletion is skipped");
    site.peer_svc_acc_change_handler(change(None, None, Some(delete.clone())), later()).await.unwrap();
    assert!(world.iam.get_service_account(&ctx, "bob-svc").await.is_err());
    site.peer_svc_acc_change_handler(change(None, None, Some(delete)), later()).await.unwrap();
}

#[tokio::test]
async fn a_policy_mapping_a_peer_sends_is_set_and_cleared() {
    let world = World::new().await;
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "bob-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&ctx, "bob", request).await.unwrap();
    world.iam.set_policy(&ctx, "readers", reader_policy()).await.unwrap();
    assert!(world.site.peer_policy_mapping_handler(None, later()).await.is_err());

    let mapping = |policy: &str| admin_types::SRPolicyMapping { user_or_group: "bob".into(), is_group: false, user_type: crate::REG_USER as i32, policy: policy.into(), ..Default::default() };
    world.site.peer_policy_mapping_handler(Some(mapping("readers")), later()).await.unwrap();
    assert_eq!(world.iam.get_user_info(&ctx, "bob").await.unwrap().policy_name, "readers");
    world.site.peer_policy_mapping_handler(Some(mapping("")), later()).await.unwrap();
    assert_eq!(world.iam.get_user_info(&ctx, "bob").await.unwrap().policy_name, "");
    let missing_policy = world.site.peer_policy_mapping_handler(Some(mapping("nothing")), later()).await.unwrap_err();
    assert!(missing_policy.to_string().contains("canned policy does not exist"), "{missing_policy}");
}

fn session_of(world: &World, extra_claims: &[(&str, serde_json::Value)]) -> crate::internal::auth::Credentials {
    let secret = crate::get_token_signing_key(&crate::AuthCtx::of(world.app)).unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!((Timestamp::now() + chrono::Duration::hours(1)).unix()));
    for (name, value) in extra_claims {
        claims.insert((*name).into(), value.clone());
    }
    crate::internal::auth::get_new_credentials_with_metadata(&mut claims, &secret).unwrap()
}

fn sts_change(credentials: &crate::internal::auth::Credentials) -> admin_types::SRSTSCredential {
    admin_types::SRSTSCredential { access_key: credentials.access_key.clone(), secret_key: credentials.secret_key.clone(), session_token: credentials.session_token.clone(), parent_user: "bob".into(), parent_policy_mapping: "readers".into() }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_sts_session_a_peer_sends_is_verified_and_stored_unless_the_site_holds_a_newer_one() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let ctx = Ctx::background();
    world.iam.set_policy(&ctx, "readers", reader_policy()).await.unwrap();
    assert!(site.peer_sts_acc_handler(None, later()).await.is_err());

    let credentials = session_of(&world, &[]);
    let mut forged = sts_change(&credentials);
    forged.session_token = "not-a-token".into();
    let error = site.peer_sts_acc_handler(Some(forged), later()).await.unwrap_err();
    assert!(error.to_string().contains("STS credential could not be verified"), "{error}");

    let change = sts_change(&credentials);
    site.peer_sts_acc_handler(Some(change.clone()), later()).await.unwrap();
    let (stored, _) = world.iam.get_temp_account(&ctx, &credentials.access_key).await.unwrap();
    assert_eq!((stored.credentials.parent_user.as_str(), stored.credentials.session_token.as_str()), ("bob", credentials.session_token.as_str()));
    site.peer_sts_acc_handler(Some(change), earlier()).await.unwrap();

    let ldap_session = session_of(&world, &[(crate::LDAP_USER_N, serde_json::json!("carol"))]);
    let error = site.peer_sts_acc_handler(Some(sts_change(&ldap_session)), later()).await.unwrap_err();
    assert!(error.to_string().contains("unable to query LDAP server for carol"), "{error}");
}
