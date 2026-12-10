use super::directory::{Session, tests::with_connector};
use super::is_auth_error;
use crate::internal::config::identity::ldap::config::Config;
use crate::internal::pkg::{ldapv3 as ldap, ldap as xldap};
use crate::prelude::Result;
use anyhow::anyhow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

mod lookup_binds_and_group_queries;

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
