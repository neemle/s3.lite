use super::iam_sys_policy_ldap::LdapPolicyLookups;
use super::iam_sys_get_list::LdapQueryLookups;
use super::test_support::stored_iam;
use crate::internal::config::identity::ldap::Config as LdapConfig;
use crate::pkg::{go_ldap, ldap};
use crate::*;
use s3lite_ctx::Ctx;

const BASE: &str = "ou=people,dc=example";
const READER: &str = "uid=reader,ou=people,dc=example";
const ALIAS: &str = "UID=reader,OU=people,DC=example";
const READERS: &str = "cn=readers,ou=groups,dc=example";
const GROUP_ALIAS: &str = "CN=readers,OU=groups,DC=example";
const OUTSIDE_GROUP: &str = "cn=former-readers,ou=outside,dc=example";

const DIRECTORY: LdapPolicyLookups = LdapPolicyLookups { user: search_user, group: search_group };

fn result_for(dn: &str) -> ldap::DNSearchResult {
    ldap::DNSearchResult { norm_dn: dn.to_owned(), ..Default::default() }
}

fn search_user(_: &LdapConfig, name: &str) -> anyhow::Result<Option<ldap::DNSearchResult>> {
    match name {
        "reader" | READER | ALIAS => Ok(Some(result_for(READER))),
        "former-user" => Ok(None),
        _ => panic!("unexpected LDAP user lookup: {name}"),
    }
}

fn search_group(
    _: &LdapConfig, session: Option<&mut ldap::Conn>, group: &str,
) -> anyhow::Result<(Option<ldap::DNSearchResult>, bool)> {
    assert!(session.is_none(), "standalone lookup owns its connection");
    match group {
        GROUP_ALIAS | READERS => Ok((Some(result_for(READERS)), true)),
        OUTSIDE_GROUP => Ok((Some(result_for(OUTSIDE_GROUP)), false)),
        _ => panic!("unexpected LDAP group lookup: {group}"),
    }
}

fn assignment(user: &str, group: &str) -> admin_types::PolicyAssociationReq {
    admin_types::PolicyAssociationReq {
        user: user.to_owned(),
        group: group.to_owned(),
        policies: vec!["readonly".to_owned()],
        ..Default::default()
    }
}

#[tokio::test]
async fn ldap_policy_attachment_uses_the_canonical_user_and_group_names() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    let user = assignment("reader", "");
    let group = assignment("", GROUP_ALIAS);
    for request in [user, group] {
        let result = iam.policy_db_update_ldap_with(&ctx, true, request, &DIRECTORY).await.unwrap();
        assert_eq!(result.1, ["readonly"]);
        assert_eq!(result.2, ["readonly"]);
    }
    let user_mappings = iam.store().get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(user_mappings.get(READER).map(String::as_str), Some("readonly"));
    assert!(!user_mappings.contains_key("reader"));
    assert_eq!(iam.get_group_description(READERS).await.unwrap().policy, "readonly");
}

#[tokio::test]
async fn departing_ldap_users_can_detach_both_the_canonical_and_legacy_mapping() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    iam.ldap_config.write().ldap.user_dn_search_base_dist_names = vec![base_dn(BASE)];
    let assignments: &dyn PolicyAssignment = &iam;
    for name in [ALIAS, READER] {
        let key = MappedPolicyKey { name, user_type: STS_USER, is_group: false };
        assignments.policy_db_set(&ctx, key, "readonly").await.unwrap();
    }
    let missing = LdapPolicyLookups { user: |_, _| Ok(None), ..DIRECTORY };
    let result = iam.policy_db_update_ldap_with(&ctx, false, assignment(ALIAS, ""), &missing).await.unwrap();
    assert_eq!(result.1, ["readonly"]);
    assert!(result.2.is_empty());
    let user_mappings = iam.store().get_all_sts_user_mappings(None).await.unwrap();
    assert!(!user_mappings.contains_key(ALIAS));
    assert!(!user_mappings.contains_key(READER));
}

#[tokio::test]
async fn ldap_assignment_rejects_a_missing_user_or_a_group_outside_the_base() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    let user = iam.policy_db_update_ldap_with(&ctx, true, assignment("former-user", ""), &DIRECTORY).await;
    assert!(s3lite_errkit::has(&user.unwrap_err(), &IamError::NoSuchUser));
    let group = iam.policy_db_update_ldap_with(&ctx, true, assignment("", OUTSIDE_GROUP), &DIRECTORY).await;
    assert!(s3lite_errkit::has(&group.unwrap_err(), &IamError::NoSuchGroup));
    assert!(iam.store().get_all_sts_user_mappings(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn native_ldap_assignment_preserves_the_unconfigured_directory_error() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    let assignments: &dyn PolicyAssignment = &iam;
    for request in [assignment(READER, ""), assignment("", READERS)] {
        let error = assignments.policy_db_update_ldap(&ctx, true, request).await.unwrap_err();
        assert_eq!(error.to_string(), "ldap is not configured");
    }
    assert!(iam.store().get_all_sts_user_mappings(None).await.unwrap().is_empty());
}

fn base_dn(base: &str) -> ldap::BaseDNInfo {
    ldap::BaseDNInfo {
        original: base.to_owned(), server_dn: base.to_owned(), parsed: go_ldap::parse_dn(base).unwrap(),
    }
}

fn configure_directory(iam: &IAMSys) {
    let mut config = iam.ldap_config.write();
    config.ldap.enabled = true;
    config.ldap.user_dn_search_base_dist_names = vec![base_dn(BASE)];
    config.ldap.group_search_base_dist_names = vec![base_dn("ou=groups,dc=example")];
}

async fn install_directory_mappings(iam: &IAMSys, ctx: &Ctx) {
    for (name, is_group) in [(READER, false), (READERS, true), ("builtin-reader", false)] {
        let key = MappedPolicyKey { name, user_type: STS_USER, is_group };
        iam.policy_db_set(ctx, key, "readonly").await.unwrap();
    }
}

#[tokio::test]
async fn directory_entity_queries_resolve_canonical_group_membership_and_keep_legacy_names() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    install_directory_mappings(&iam, &ctx).await;
    let legacy = MappedPolicyKey { name: ALIAS, user_type: STS_USER, is_group: false };
    iam.policy_db_set(&ctx, legacy, "readonly").await.unwrap();
    let lookups = LdapQueryLookups {
        user: |_, name| {
            assert!(matches!(name, ALIAS | READER));
            Ok(Some((result_for(READER), vec![READERS.to_owned()])))
        },
        group: search_group,
    };
    let query = admin_types::PolicyEntitiesQuery {
        users: vec![ALIAS.to_owned(), READER.to_owned()],
        groups: vec![GROUP_ALIAS.to_owned(), OUTSIDE_GROUP.to_owned()],
        ..Default::default()
    };
    let result = iam.query_ldap_policy_entities_with(&ctx, query, &lookups).await.unwrap();
    let canonical = result.user_mappings.iter().find(|item| item.user == READER).unwrap();
    assert_eq!(canonical.member_of_mappings.as_ref().unwrap()[0].group, READERS);
    assert!(result.group_mappings.iter().any(|item| item.group == READERS));
    assert!(!result.group_mappings.iter().any(|item| item.group == OUTSIDE_GROUP));
    assert!(result.user_mappings.iter().any(|item| item.user == ALIAS));
}

#[tokio::test]
async fn ldap_entity_queries_require_the_directory_to_be_enabled() {
    let iam = super::test_support::stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let directory: &dyn LdapDirectory = &iam;
    let error = directory.query_ldap_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
    let error = directory.list_ldap_users(&ctx).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
}

#[tokio::test]
async fn a_departed_group_can_remove_its_last_policy_from_the_legacy_and_canonical_names() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    for name in [GROUP_ALIAS, READERS] {
        let key = MappedPolicyKey { name, user_type: STS_USER, is_group: true };
        iam.policy_db_set(&ctx, key, "readonly").await.unwrap();
        assert_eq!(iam.get_group_description(name).await.unwrap().policy, "readonly");
    }
    let no_group = LdapPolicyLookups { group: |_, _, _| Ok((None, false)), ..DIRECTORY };
    let (_, removed, remaining) = iam.policy_db_update_ldap_with(&ctx, false, assignment("", GROUP_ALIAS), &no_group).await.unwrap();
    assert_eq!(removed, ["readonly"]);
    assert!(remaining.is_empty());
    for name in [GROUP_ALIAS, READERS] {
        assert!(iam.get_group_description(name).await.unwrap().policy.is_empty());
    }
}

#[tokio::test]
async fn ldap_listings_and_builtin_policy_queries_filter_out_the_other_user_system() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    install_directory_mappings(&iam, &ctx).await;
    let directory: &dyn LdapDirectory = &iam;
    let listed = directory.list_ldap_users(&ctx).await.unwrap();
    assert_eq!(listed.keys().collect::<Vec<_>>(), [READER]);
    let query = admin_types::PolicyEntitiesQuery::default();
    let directory_result = directory.query_ldap_policy_entities(&ctx, query.clone()).await.unwrap();
    let directory_readonly = directory_result.policy_mappings.iter().find(|item| item.policy == "readonly").unwrap();
    assert_eq!(directory_readonly.groups, [READERS]);
    let builtin: &dyn PolicyEntityQueries = &iam;
    let internal_result = builtin.query_policy_entities(&ctx, query).await.unwrap();
    let internal_readonly = internal_result.policy_mappings.iter().find(|item| item.policy == "readonly").unwrap();
    assert!(internal_readonly.groups.is_empty());
    assert_eq!(internal_readonly.users, ["builtin-reader"]);
}

#[tokio::test]
async fn an_entity_query_still_asks_about_a_user_the_directory_no_longer_returns() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    install_directory_mappings(&iam, &ctx).await;
    let gone = LdapQueryLookups {
        user: |_, name| { assert_eq!(name, READER); Ok(None) },
        group: search_group,
    };
    let query = admin_types::PolicyEntitiesQuery { users: vec![READER.to_owned()], ..Default::default() };

    let result = iam.query_ldap_policy_entities_with(&ctx, query, &gone).await.unwrap();

    let kept = result.user_mappings.iter().find(|item| item.user == READER).expect("the name is queried exactly as written");
    assert!(kept.member_of_mappings.is_none(), "the directory resolved no groups for a departed user");
    assert_eq!(kept.policies.as_ref().unwrap(), &["readonly".to_owned()]);
}
#[tokio::test]
async fn a_departed_user_already_recorded_as_its_canonical_name_is_detached_once() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    let key = MappedPolicyKey { name: READER, user_type: STS_USER, is_group: false };
    iam.policy_db_set(&ctx, key, "readonly").await.unwrap();
    let missing = LdapPolicyLookups { user: |_, _| Ok(None), ..DIRECTORY };

    let (_, removed, remaining) = iam.policy_db_update_ldap_with(&ctx, false, assignment(READER, ""), &missing).await.unwrap();

    assert_eq!(removed, ["readonly"], "the canonical name is the only mapping the detach had to touch");
    assert!(remaining.is_empty());
    assert!(iam.store().get_all_sts_user_mappings(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_name_that_is_not_a_name_of_the_directory_cannot_have_a_policy_detached() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    let missing = LdapPolicyLookups { user: |_, _| Ok(None), ..DIRECTORY };

    let error = iam.policy_db_update_ldap_with(&ctx, false, assignment("departed-reader", ""), &missing).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser), "only a directory name may be detached without the directory");
    assert!(iam.store().get_all_sts_user_mappings(None).await.unwrap().is_empty());
}
