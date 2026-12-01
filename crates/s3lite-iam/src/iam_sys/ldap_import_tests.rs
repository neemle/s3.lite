use super::*;
use crate::iam_sys::test_support::{iam_over_client, local_iam, outage_client, stored_iam};
use std::io::{ErrorKind, Error as IoError};
use std::sync::atomic::Ordering;

const BIND_DN: &str = "uid=directory-lookup,ou=services,dc=example";
const BIND_SECRET: &str = "unit-directory-bind-key";
const READER: &str = "uid=reader,ou=people,dc=example";
const READER_ALIAS: &str = "UID=reader,OU=people,DC=example";
const SECOND_READER_ALIAS: &str = "uid=reader,OU=people,DC=example";
const TEAM: &str = "cn=auditors,ou=groups,dc=example";
const TEAM_ALIAS: &str = "CN=auditors,OU=groups,DC=example";
const ARCHIVED_TEAM: &str = "cn=archived,ou=groups,dc=example";
const OUTSIDE_GROUP: &str = "CN=legacy,OU=outside,DC=example";
const OUTSIDE_USER: &str = "uid=retired,ou=outside,dc=example";
const DEPARTED_USER: &str = "uid=departed,ou=people,dc=example";
const UNREADABLE_USER: &str = "uid=unreadable,ou=people,dc=example";
const UNREADABLE_GROUP: &str = "cn=unreadable,ou=groups,dc=example";

#[derive(Default)]
struct DirectorySession {
    bound: bool,
}

const DIRECTORY: LdapImportPort<DirectorySession> = LdapImportPort {
    open: |_| Ok(DirectorySession::default()),
    bind: bind_for_lookup,
    user: find_user,
    group: find_group,
};

fn bind_for_lookup(config: &ldap::Config, session: &mut DirectorySession) -> Result<()> {
    assert!(!session.bound);
    assert_eq!(config.lookup_bind_dn, BIND_DN);
    assert_eq!(config.lookup_bind_password, BIND_SECRET);
    session.bound = true;
    Ok(())
}

fn found(norm_dn: &str, under_base: bool) -> DnLookup {
    let entry = ldap::DNSearchResult { norm_dn: norm_dn.to_owned(), ..Default::default() };
    Ok((Some(entry), under_base))
}

fn find_user(_: &LdapConfig, session: &mut DirectorySession, dn: &str) -> DnLookup {
    assert!(session.bound);
    match dn {
        READER | READER_ALIAS | SECOND_READER_ALIAS => found(READER, true),
        OUTSIDE_USER => found(OUTSIDE_USER, false),
        DEPARTED_USER => Ok((None, false)),
        UNREADABLE_USER => Err(IoError::from(ErrorKind::ConnectionReset).into()),
        _ => panic!("unexpected user DN {dn}"),
    }
}

fn find_group(_: &LdapConfig, session: Option<&mut DirectorySession>, dn: &str) -> DnLookup {
    assert!(session.unwrap().bound);
    match dn {
        TEAM | TEAM_ALIAS => found(TEAM, true),
        OUTSIDE_GROUP => found("cn=legacy,ou=outside,dc=example", false),
        ARCHIVED_TEAM => Ok((None, false)),
        UNREADABLE_GROUP => Err(IoError::from(ErrorKind::ConnectionReset).into()),
        _ => panic!("unexpected group DN {dn}"),
    }
}

fn configure_directory(iam: &IAMSys) {
    let mut config = iam.ldap_config.write();
    config.ldap.lookup_bind_dn = BIND_DN.to_owned();
    config.ldap.lookup_bind_password = BIND_SECRET.to_owned();
}

fn access_key(parent: &str, groups: &[&str]) -> admin_types::SRSvcAccCreate {
    admin_types::SRSvcAccCreate {
        parent: parent.to_owned(),
        secret_key: "unit-imported-account-key".to_owned(),
        groups: groups.iter().map(|group| group.to_string()).collect(),
        ..Default::default()
    }
}

#[tokio::test]
async fn both_live_import_entry_points_report_a_disabled_directory() {
    let iam = local_iam();
    let ctx = Ctx::background();
    let directory: &dyn LdapDirectory = &iam;
    let mut keys = HashMap::from([("reader".to_owned(), access_key(READER, &[]))]);
    let (skipped, error) = directory.normalize_ldap_access_keypairs(&ctx, &mut keys).await;
    assert!(skipped.is_empty());
    assert_eq!(error.unwrap().to_string(), "ldap is not configured");
    assert_eq!(keys["reader"].parent, READER);

    let mut mappings = HashMap::from([(READER.to_owned(), new_mapped_policy("readonly"))]);
    let error = directory.normalize_ldap_mapping_import(&ctx, false, &mut mappings).await.unwrap_err();
    assert_eq!(error.to_string(), "ldap is not configured");
    assert_eq!(mappings[READER].policies, "readonly");
}

#[test]
fn import_propagates_connection_and_bind_failures_without_rewriting_requests() {
    let iam = local_iam();
    let cases = [
        (LdapImportPort { open: |_| Err(IoError::from(ErrorKind::ConnectionRefused).into()), ..DIRECTORY },
            ErrorKind::ConnectionRefused),
        (LdapImportPort { bind: |_, _| Err(IoError::from(ErrorKind::PermissionDenied).into()), ..DIRECTORY },
            ErrorKind::PermissionDenied),
    ];
    let original = HashMap::from([("reader".to_owned(), access_key(READER_ALIAS, &[TEAM_ALIAS]))]);
    for (port, expected) in cases {
        let mut requests = original.clone();
        let (skipped, error) = iam.normalize_ldap_access_keypairs_with(&port, &mut requests);
        assert!(skipped.is_empty());
        assert_eq!(error.unwrap().downcast::<IoError>().unwrap().kind(), expected);
        assert_eq!(requests, original);
    }
}

#[test]
fn an_account_import_normalizes_live_entries_and_flags_users_outside_the_directory() {
    let iam = local_iam();
    configure_directory(&iam);
    let mut requests = HashMap::from([
        ("normalize".to_owned(), access_key(READER_ALIAS, &[TEAM_ALIAS, OUTSIDE_GROUP, ARCHIVED_TEAM])),
        ("local".to_owned(), access_key("builtin-reader", &[])),
        ("canonical".to_owned(), access_key(READER, &[TEAM])),
        ("retired".to_owned(), access_key(OUTSIDE_USER, &[])),
        ("departed".to_owned(), access_key(DEPARTED_USER, &[])),
    ]);
    let original = requests.clone();
    let (mut skipped, error) = iam.normalize_ldap_access_keypairs_with(&DIRECTORY, &mut requests);
    assert!(error.is_none());
    skipped.sort();
    assert_eq!(skipped, ["departed", "retired"]);
    assert_eq!(requests["normalize"].parent, READER);
    assert_eq!(requests["normalize"].groups, [TEAM, "cn=legacy,ou=outside,dc=example"]);
    assert_eq!(requests["normalize"].secret_key, original["normalize"].secret_key);
    for key in ["local", "canonical", "retired", "departed"] {
        assert_eq!(requests[key], original[key]);
    }
}

#[test]
fn failed_user_or_group_validation_leaves_the_import_batch_untouched() {
    let iam = local_iam();
    configure_directory(&iam);
    let mut requests = HashMap::from([
        ("valid".to_owned(), access_key(READER_ALIAS, &[TEAM_ALIAS])),
        ("failed-user".to_owned(), access_key(UNREADABLE_USER, &[])),
        ("failed-group".to_owned(), access_key(READER, &[UNREADABLE_GROUP])),
    ]);
    let original = requests.clone();
    let (skipped, error) = iam.normalize_ldap_access_keypairs_with(&DIRECTORY, &mut requests);
    assert!(skipped.is_empty());
    let error = error.unwrap().to_string();
    assert!(error.contains("could not validate parent"));
    assert!(error.contains("could not validate group"));
    assert_eq!(requests, original);
}

#[tokio::test]
async fn mapping_import_folds_equal_user_aliases_and_reports_unavailable_directory_entries() {
    let iam = stored_iam().await;
    configure_directory(&iam);
    let mut mappings = HashMap::from([
        (READER_ALIAS.to_owned(), new_mapped_policy("readonly,writeonly")),
        (SECOND_READER_ALIAS.to_owned(), new_mapped_policy("writeonly,readonly")),
        (DEPARTED_USER.to_owned(), new_mapped_policy("readonly")),
        (OUTSIDE_USER.to_owned(), new_mapped_policy("readonly")),
        ("builtin-reader".to_owned(), new_mapped_policy("readonly")),
    ]);
    let ctx = Ctx::background();
    let mut skipped = iam.normalize_ldap_mapping_import_with(&DIRECTORY, &ctx, false, &mut mappings).await.unwrap();
    skipped.sort();
    assert_eq!(skipped, [DEPARTED_USER, OUTSIDE_USER]);
    assert!(!mappings.contains_key(READER_ALIAS));
    assert!(!mappings.contains_key(SECOND_READER_ALIAS));
    assert_eq!(mappings[READER].policy_set().len(), 2);
    assert_eq!(mappings["builtin-reader"].policies, "readonly");
}

#[tokio::test]
async fn group_mapping_import_moves_an_alias_and_removes_its_stale_stored_mapping() {
    let iam = stored_iam().await;
    configure_directory(&iam);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: TEAM_ALIAS, user_type: STS_USER, is_group: true };
    iam.policy_db_set(&ctx, key, "readonly").await.unwrap();
    let mut mappings = HashMap::from([(TEAM_ALIAS.to_owned(), new_mapped_policy("readonly"))]);
    let skipped = iam.normalize_ldap_mapping_import_with(&DIRECTORY, &ctx, true, &mut mappings).await.unwrap();
    assert!(skipped.is_empty());
    assert!(!mappings.contains_key(TEAM_ALIAS));
    assert_eq!(mappings[TEAM].policies, "readonly");
    assert!(!iam.get_stored_ldap_policy_mapping_keys(&ctx, true).await.includes(TEAM_ALIAS));
}

#[tokio::test]
async fn an_import_rejects_inconsistent_policies_of_two_aliases_for_the_same_user() {
    let iam = stored_iam().await;
    configure_directory(&iam);
    let mut mappings = HashMap::from([
        (READER_ALIAS.to_owned(), new_mapped_policy("readonly")),
        (SECOND_READER_ALIAS.to_owned(), new_mapped_policy("writeonly")),
    ]);
    let ctx = Ctx::background();
    let error = iam.normalize_ldap_mapping_import_with(&DIRECTORY, &ctx, false, &mut mappings).await.unwrap_err();
    assert!(error.to_string().contains("multiple DNs map to the same LDAP DN"));
    assert_eq!(mappings[READER_ALIAS].policies, "readonly");
    assert_eq!(mappings[SECOND_READER_ALIAS].policies, "writeonly");
    assert!(!mappings.contains_key(READER));
}

#[tokio::test]
async fn directory_search_errors_abort_policy_import_without_modifying_the_input() {
    let iam = stored_iam().await;
    configure_directory(&iam);
    let mut mappings = HashMap::from([
        (READER_ALIAS.to_owned(), new_mapped_policy("readonly")),
        (UNREADABLE_USER.to_owned(), new_mapped_policy("readonly")),
    ]);
    let ctx = Ctx::background();
    let error = iam.normalize_ldap_mapping_import_with(&DIRECTORY, &ctx, false, &mut mappings).await.unwrap_err();
    assert!(error.to_string().contains(UNREADABLE_USER));
    assert_eq!(mappings[READER_ALIAS].policies, "readonly");
    assert!(!mappings.contains_key(READER));
}

#[tokio::test]
async fn a_mapping_already_written_under_the_canonical_dn_survives_the_import() {
    let iam = stored_iam().await;
    configure_directory(&iam);
    let ctx = Ctx::background();
    for name in [READER, READER_ALIAS] {
        let key = MappedPolicyKey { name, user_type: STS_USER, is_group: false };
        iam.policy_db_set(&ctx, key, "readonly").await.unwrap();
    }
    let mut mappings = HashMap::from([
        (READER.to_owned(), new_mapped_policy("readonly")),
        (READER_ALIAS.to_owned(), new_mapped_policy("readonly")),
    ]);

    let skipped = iam.normalize_ldap_mapping_import_with(&DIRECTORY, &ctx, false, &mut mappings).await.unwrap();

    assert!(skipped.is_empty());
    assert_eq!(mappings.keys().map(String::as_str).collect::<Vec<_>>(), [READER], "the alias folds into the canonical key");
    let stored = iam.store().get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(stored.get(READER).map(String::as_str), Some("readonly"), "the canonical mapping is not deleted");
    assert!(!stored.contains_key(READER_ALIAS));
}

#[tokio::test]
async fn a_stored_mapping_the_directory_cannot_rewrite_stays_where_it_is() {
    let (client, records) = outage_client();
    let iam = iam_over_client(client, LDAP_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    configure_directory(&iam);
    let alias = MappedPolicyKey { name: READER_ALIAS, user_type: STS_USER, is_group: false };
    iam.policy_db_set(&ctx, alias, "readonly").await.unwrap();

    records.refusing.store(true, Ordering::Relaxed);
    let mut mappings = HashMap::from([(READER_ALIAS.to_owned(), new_mapped_policy("readonly"))]);
    let skipped = iam.normalize_ldap_mapping_import_with(&DIRECTORY, &ctx, false, &mut mappings).await.unwrap();

    assert!(skipped.is_empty());
    assert_eq!(mappings.keys().map(String::as_str).collect::<Vec<_>>(), [READER], "the request is normalized in memory");
    let stored = iam.store().get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(stored.get(READER_ALIAS).map(String::as_str), Some("readonly"),
        "the stale alias mapping survives an outage and is retried by the next import");
}

#[test]
fn an_already_canonical_parent_is_still_rewritten_when_only_its_group_is_an_alias() {
    let iam = local_iam();
    configure_directory(&iam);
    let mut requests = HashMap::from([("groups-only".to_owned(), access_key(READER, &[TEAM_ALIAS]))]);
    let original = requests.clone();

    let (skipped, error) = iam.normalize_ldap_access_keypairs_with(&DIRECTORY, &mut requests);

    assert!(skipped.is_empty());
    assert!(error.is_none());
    assert_eq!(requests["groups-only"].parent, READER, "the parent already was the canonical DN");
    assert_eq!(requests["groups-only"].groups, [TEAM], "the alias group is replaced by the DN the directory returned");
    assert_eq!(requests["groups-only"].secret_key, original["groups-only"].secret_key, "only the DN fields are rewritten");
}

#[tokio::test]
async fn a_mapping_import_stops_when_the_directory_cannot_be_opened() {
    let iam = local_iam();
    let ctx = Ctx::background();
    let port = LdapImportPort { open: |_| Err(IoError::from(ErrorKind::ConnectionRefused).into()), ..DIRECTORY };
    let mut mappings = HashMap::from([(READER.to_owned(), new_mapped_policy("readonly"))]);
    let error = iam.normalize_ldap_mapping_import_with(&port, &ctx, false, &mut mappings).await.unwrap_err();
    assert_eq!(error.downcast::<IoError>().unwrap().kind(), ErrorKind::ConnectionRefused);
    assert_eq!(mappings[READER].policies, "readonly", "no stored key was read, so the request is left as it was sent");
}
