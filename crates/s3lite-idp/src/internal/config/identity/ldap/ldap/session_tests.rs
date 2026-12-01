use super::directory::{Session, tests::with_connector};
use super::is_auth_error;
use crate::internal::config::identity::ldap::config::Config;
use crate::internal::pkg::{go_ldap as ldap, ldap as xldap};
use crate::prelude::Result;
use anyhow::anyhow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

const USER: &str = "uid=backup,ou=People,dc=example,dc=org";
const LOOKUP_DN: &str = "cn=svc,dc=example,dc=org";
const GROUP: &str = "cn=backups,ou=Groups,dc=example,dc=org";
const PASSWORD: &str = "backup-session-password";

enum Step {
    LookupBind(Result<()>),
    LookupUser(&'static str, Result<xldap::DNSearchResult>),
    Bind(&'static str, &'static str, Result<()>),
    LookupDn(&'static str, &'static [&'static str], Result<Option<xldap::DNSearchResult>>),
    Groups(&'static str, &'static str, Result<Vec<String>>),
    Search(&'static str, Result<ldap::SearchResult>),
}

struct Script(Rc<RefCell<VecDeque<Step>>>);

impl Script {
    fn next(&self) -> Step {
        self.0.borrow_mut().pop_front().expect("all directory calls are scripted")
    }
}

impl Session for Script {
    fn lookup_bind(&mut self, config: &xldap::Config) -> Result<()> {
        let Step::LookupBind(result) = self.next() else { panic!("expected lookup service bind") };
        assert_eq!(config.lookup_bind_dn, LOOKUP_DN);
        assert_eq!(config.lookup_bind_password, "lookup-service-password");
        result
    }

    fn bind(&mut self, dn: &str, password: &str) -> Result<()> {
        let Step::Bind(expected_dn, expected_password, result) = self.next() else { panic!("expected user bind") };
        assert_eq!((dn, password), (expected_dn, expected_password));
        result
    }

    fn lookup_username(&mut self, _: &xldap::Config, username: &str) -> Result<xldap::DNSearchResult> {
        let Step::LookupUser(expected, result) = self.next() else { panic!("expected login search") };
        assert_eq!(username, expected);
        result
    }

    fn lookup_dn(&mut self, dn: &str, attributes: &[String]) -> Result<Option<xldap::DNSearchResult>> {
        let Step::LookupDn(expected_dn, expected_attributes, result) = self.next() else { panic!("expected DN search") };
        assert_eq!(dn, expected_dn);
        assert_eq!(attributes, expected_attributes);
        result
    }

    fn groups(&mut self, _: &xldap::Config, username: &str, dn: &str) -> Result<Vec<String>> {
        let Step::Groups(expected_username, expected_dn, result) = self.next() else { panic!("expected group search") };
        assert_eq!((username, dn), (expected_username, expected_dn));
        result
    }

    fn search_entries(&mut self, request: &ldap::SearchRequest) -> Result<ldap::SearchResult> {
        let Step::Search(expected_dn, result) = self.next() else { panic!("expected base object search") };
        assert_eq!(request.base_dn, expected_dn);
        assert_eq!(request.scope, ldap::SCOPE_BASE_OBJECT);
        assert_eq!(request.filter, "(uid=*)");
        result
    }
}

fn script<T>(steps: Vec<Step>, operation: impl FnOnce(&Config) -> T) -> T {
    let mut config = Config {
        ldap: xldap::Config {
            enabled: true,
            server_addr: "directory.example.org:636".into(),
            lookup_bind_dn: LOOKUP_DN.into(),
            lookup_bind_password: "lookup-service-password".into(),
            user_dn_search_base_dist_name: "ou=People,dc=example,dc=org".into(),
            user_dn_search_filter: "(uid=%s)".into(),
            user_dn_attributes: "uid".into(),
            group_search_base_dist_name: "ou=Groups,dc=example,dc=org".into(),
            group_search_filter: "(member=%d)".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let validated = config.ldap.validate_offline();
    assert!(validated.is_ok(), "{validated}");
    let steps = Rc::new(RefCell::new(VecDeque::from(steps)));
    let scripted = steps.clone();
    let output = with_connector(
        move |settings| {
            assert_eq!(settings.server_addr, "directory.example.org:636");
            Ok(Box::new(Script(scripted.clone())))
        },
        || operation(&config),
    );
    assert!(steps.borrow().is_empty());
    output
}

fn dn(value: &str) -> xldap::DNSearchResult {
    let parsed = ldap::parse_dn(value).unwrap();
    xldap::DNSearchResult {
        norm_dn: parsed.string(),
        parsed,
        actual_dn: value.into(),
        attributes: HashMap::from([("uid".into(), vec!["backup".into()])]),
    }
}

#[test]
fn a_successful_user_bind_rebinds_the_lookup_service_before_reading_groups() {
    let (identity, groups) = script(
        vec![
            Step::LookupBind(Ok(())),
            Step::LookupUser("backup", Ok(dn(USER))),
            Step::Bind(USER, PASSWORD, Ok(())),
            Step::LookupBind(Ok(())),
            Step::Groups("backup", USER, Ok(vec![GROUP.into()])),
        ],
        |config| config.bind("backup", PASSWORD).unwrap(),
    );

    assert_eq!(identity.actual_dn, USER);
    assert_eq!(identity.attributes["uid"], ["backup"]);
    assert_eq!(groups, [GROUP]);
}

#[test]
fn bad_credentials_end_the_session_without_a_group_search() {
    for (password, failure) in [
        ("wrong-password", ldap::new_error(49, "invalid credentials")),
        ("", ldap::Conn::default().bind(USER, "").unwrap_err()),
    ] {
        let expected = failure.to_string();
        let error = script(
            vec![
                Step::LookupBind(Ok(())),
                Step::LookupUser("backup", Ok(dn(USER))),
                Step::Bind(USER, password, Err(failure)),
            ],
            |config| config.bind("backup", password).unwrap_err(),
        );

        assert!(is_auth_error(&error));
        assert_eq!(error.to_string(), format!("LDAP auth failed for DN {USER}: {expected}"));
    }
}

#[test]
fn missing_logins_are_auth_failures_and_directory_problems_are_distinct() {
    for (login, failure, is_authentication) in [
        ("", "user DN not found for: ", true),
        ("backup", "multiple DNs for backup found - please fix the search filter", false),
    ] {
        let error = script(
            vec![Step::LookupBind(Ok(())), Step::LookupUser(login, Err(anyhow!(failure)))],
            |config| config.bind(login, "").unwrap_err(),
        );

        assert_eq!(is_auth_error(&error), is_authentication);
        assert_eq!(error.to_string(), format!("Unable to find user DN: {failure}"));
    }

    let failure = script(vec![Step::LookupBind(Err(anyhow!("lookup service bind unavailable")))], |config| {
        config.bind("backup", PASSWORD).unwrap_err()
    });
    assert!(!is_auth_error(&failure));
    assert_eq!(failure.to_string(), "lookup service bind unavailable");
}

#[test]
fn lookup_by_short_name_returns_the_directorys_dn_and_groups() {
    let result = script(
        vec![
            Step::LookupBind(Ok(())),
            Step::LookupUser("backup", Ok(dn(USER))),
            Step::Groups("backup", USER, Ok(vec![GROUP.into()])),
        ],
        |config| config.lookup_user_dn("backup").unwrap(),
    );
    assert_eq!(result.0.actual_dn, USER);
    assert_eq!(result.1, [GROUP]);

    let error = script(
        vec![Step::LookupBind(Ok(())), Step::LookupUser("backup", Err(anyhow!("directory unavailable")))],
        |config| config.lookup_user_dn("backup").unwrap_err(),
    );
    assert_eq!(error.to_string(), "Unable to find user DN: directory unavailable");
}

#[test]
fn validation_resolves_short_names_and_reports_directory_errors() {
    let account = script(
        vec![Step::LookupBind(Ok(())), Step::LookupUser("backup", Ok(dn(USER)))],
        |config| config.get_validated_dn_for_username("backup").unwrap().unwrap(),
    );
    assert_eq!(account.actual_dn, USER);

    let error = script(
        vec![Step::LookupBind(Ok(())), Step::LookupUser("backup", Err(anyhow!("directory unavailable")))],
        |config| config.get_validated_dn_for_username("backup").unwrap_err(),
    );
    assert_eq!(error.to_string(), "Unable to find user DN: directory unavailable");

    let error = script(Vec::new(), |config| {
        config.get_validated_user_dn(&mut ldap::Conn::default(), USER).unwrap_err()
    });
    assert!(error.to_string().contains("connection closed"));
}

#[test]
fn existing_distinguished_names_must_belong_to_the_configured_base() {
    const BOUNDARY: &str = "cn=Backup\\, West,ou=Contractors,dc=example,dc=org";
    for (principal, expected) in [(USER, Some(USER)), (BOUNDARY, None)] {
        let result = script(
            vec![Step::LookupBind(Ok(())), Step::LookupDn(principal, &["uid"], Ok(Some(dn(principal))))],
            |config| config.get_validated_dn_for_username(principal).unwrap(),
        );

        assert_eq!(result.as_ref().map(|user| user.actual_dn.as_str()), expected);
    }

    let error = script(
        vec![Step::LookupBind(Ok(())), Step::LookupDn(USER, &["uid"], Err(anyhow!("search unavailable")))],
        |config| config.get_validated_dn_for_username(USER).unwrap_err(),
    );
    assert_eq!(error.to_string(), format!("Error looking up DN {USER}: search unavailable"));
}

#[test]
fn group_lookup_distinguishes_missing_and_present_base_entries() {
    for found in [true, false] {
        let result = script(
            vec![Step::LookupBind(Ok(())), Step::LookupDn(GROUP, &[], Ok(found.then(|| dn(GROUP))))],
            |config| config.get_validated_group_dn(None, GROUP).unwrap(),
        );

        assert_eq!(result.1, found);
        assert_eq!(result.0.as_ref().map(|group| group.actual_dn.as_str()), found.then_some(GROUP));
    }

    let error = Config::default().get_validated_group_dn(Some(&mut ldap::Conn::default()), GROUP).unwrap_err();
    assert_eq!(error.to_string(), "no Base DNs given");
}

#[test]
fn group_queries_accept_a_login_or_a_validated_dn() {
    let missing = script(
        vec![Step::LookupBind(Ok(())), Step::LookupUser("missing", Err(anyhow!("user DN not found for: missing")))],
        |config| config.get_validated_dn_with_groups("missing").unwrap(),
    );
    assert!(missing.is_none());

    let unqualified = script(
        vec![Step::LookupBind(Ok(())), Step::LookupDn(USER, &["uid"], Ok(None))],
        |config| config.get_validated_dn_with_groups(USER).unwrap_err(),
    );
    assert!(unqualified.to_string().contains("Unable to find user DN"));

    for (principal, login, query) in [
        ("backup", "backup", Step::LookupUser("backup", Ok(dn(USER)))),
        (USER, "", Step::LookupDn(USER, &["uid"], Ok(Some(dn(USER))))),
    ] {
        let result = script(
            vec![Step::LookupBind(Ok(())), query, Step::Groups(login, USER, Ok(vec![GROUP.into()]))],
            |config| config.get_validated_dn_with_groups(principal).unwrap().unwrap(),
        );
        assert_eq!(result.0.actual_dn, USER);
        assert_eq!(result.1, [GROUP]);
    }
}

#[test]
fn refresh_treats_referrals_and_missing_entries_as_ineligible() {
    const GONE: &str = "uid=gone,ou=People,dc=example,dc=org";
    const REFERRED: &str = "uid=referred,ou=People,dc=example,dc=org";
    let qualification = script(
        vec![
            Step::LookupBind(Ok(())),
            Step::Search(USER, Ok(ldap::SearchResult {
                entries: vec![ldap::Entry { dn: USER.into(), ..Default::default() }],
                ..Default::default()
            })),
            Step::Search(GONE, Err(ldap::new_error(32, "no such object"))),
            Step::Search(REFERRED, Ok(ldap::SearchResult {
                referrals: vec!["ldaps://other.example.org".into()],
                ..Default::default()
            })),
        ],
        |config| config.get_non_eligible_user_dist_names(&[USER.into(), GONE.into(), REFERRED.into()]).unwrap(),
    );

    assert_eq!(qualification, [dn(GONE).norm_dn, dn(REFERRED).norm_dn]);

    let failure = script(
        vec![Step::LookupBind(Ok(())), Step::Search(USER, Err(ldap::new_error(51, "directory busy")))],
        |config| config.get_non_eligible_user_dist_names(&[USER.into()]).unwrap_err(),
    );
    assert!(ldap::is_error_with_code(&failure, 51));
}

#[test]
fn membership_refresh_uses_each_known_login_to_look_up_groups() {
    const SECOND: &str = "uid=restore,ou=People,dc=example,dc=org";
    let members = script(
        vec![
            Step::LookupBind(Ok(())),
            Step::Groups("backup", USER, Ok(vec![GROUP.into(), GROUP.into()])),
            Step::Groups("", SECOND, Ok(Vec::new())),
        ],
        |config| config.lookup_group_memberships(&[USER.into(), SECOND.into()], &HashMap::from([(USER.into(), "backup".into())])).unwrap(),
    );

    assert_eq!(members[USER].len(), 1);
    assert!(members[USER].includes(GROUP));
    assert!(members[SECOND].is_empty());
}

#[test]
fn directory_operations_preserve_connection_and_lookup_bind_failures() {
    let operations: [fn(&Config) -> Result<()>; 6] = [
        |cfg| cfg.lookup_user_dn("backup").map(|_| ()),
        |cfg| cfg.get_validated_dn_for_username("backup").map(|_| ()),
        |cfg| cfg.get_validated_group_dn(None, GROUP).map(|_| ()),
        |cfg| cfg.get_validated_dn_with_groups("backup").map(|_| ()),
        |cfg| cfg.get_non_eligible_user_dist_names(&[USER.into()]).map(|_| ()),
        |cfg| cfg.lookup_group_memberships(&[USER.into()], &HashMap::new()).map(|_| ()),
    ];
    for operation in operations {
        let offline = operation(&Config::default()).unwrap_err();
        assert_eq!(offline.to_string(), "ldap is not configured");
        let lookup = script(vec![Step::LookupBind(Err(anyhow!("lookup account disabled")))], operation).unwrap_err();
        assert_eq!(lookup.to_string(), "lookup account disabled");
        assert!(!is_auth_error(&lookup));
    }
}

#[test]
fn an_unavailable_group_search_never_returns_partial_membership() {
    let lookup = |failure: &'static str| vec![
        Step::LookupBind(Ok(())),
        Step::LookupUser("backup", Ok(dn(USER))),
        Step::Groups("backup", USER, Err(anyhow!(failure))),
    ];
    let error = script(lookup("group directory unavailable"), |cfg| cfg.lookup_user_dn("backup").unwrap_err());
    assert_eq!(error.to_string(), "group directory unavailable");
    let error = script(lookup("group query disconnected"), |cfg| cfg.get_validated_dn_with_groups("backup").unwrap_err());
    assert_eq!(error.to_string(), "group query disconnected");
    let error = script(vec![Step::LookupBind(Ok(())), Step::Groups("", USER, Err(anyhow!("membership query failed")))],
        |cfg| cfg.lookup_group_memberships(&[USER.into()], &HashMap::new()).unwrap_err(),
    );
    assert_eq!(error.to_string(), "membership query failed");

    for step in [
        vec![Step::LookupBind(Err(anyhow!("lookup rebind failed")))],
        vec![Step::LookupBind(Ok(())), Step::Groups("backup", USER, Err(anyhow!("groups unavailable")))],
    ] {
        let mut sequence = vec![Step::LookupBind(Ok(())), Step::LookupUser("backup", Ok(dn(USER))), Step::Bind(USER, PASSWORD, Ok(()))];
        sequence.extend(step);
        let error = script(sequence, |cfg| cfg.bind("backup", PASSWORD).unwrap_err());
        assert!(error.to_string() == "lookup rebind failed" || error.to_string() == "groups unavailable");
        assert!(!is_auth_error(&error));
    }
}

#[test]
fn validation_returns_directory_errors_for_both_login_and_full_dn_group_queries() {
    for (principal, query, expected) in [
        ("backup", Step::LookupUser("backup", Err(anyhow!("directory disconnected"))), "Unable to find user DN: directory disconnected".to_string()),
        (USER, Step::LookupDn(USER, &["uid"], Err(anyhow!("directory disconnected"))), format!("Error looking up DN {USER}: directory disconnected")),
    ] {
        let error = script(vec![Step::LookupBind(Ok(())), query], |cfg| cfg.get_validated_dn_with_groups(principal).unwrap_err());
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn an_ineligible_stored_account_still_requires_a_parseable_distinguished_name() {
    const OLD_USER_NAME: &str = "archived-login";
    let error = script(vec![Step::LookupBind(Ok(())), Step::Search(OLD_USER_NAME, Ok(ldap::SearchResult::default()))],
        |cfg| cfg.get_non_eligible_user_dist_names(&[OLD_USER_NAME.into()]).unwrap_err(),
    );
    assert_eq!(error.to_string(), ldap::parse_dn(OLD_USER_NAME).unwrap_err().to_string());
}
