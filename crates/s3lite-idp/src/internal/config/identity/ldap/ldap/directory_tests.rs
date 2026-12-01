use super::{Session, xldap};
use crate::prelude::Result;
use std::cell::RefCell;
use std::rc::Rc;

type Connector = Rc<dyn Fn(&xldap::Config) -> Result<Box<dyn Session>>>;

thread_local! {
    static CONNECTOR: RefCell<Option<Connector>> = const { RefCell::new(None) };
}

pub(super) fn open(config: &xldap::Config) -> Option<Result<Box<dyn Session>>> {
    let connector = CONNECTOR.with(|connector| connector.borrow().clone());
    connector.map(|connect| connect(config))
}

pub(in crate::internal::config::identity::ldap::ldap) fn with_connector<T>(
    connector: impl Fn(&xldap::Config) -> Result<Box<dyn Session>> + 'static,
    operation: impl FnOnce() -> T,
) -> T {
    struct Reset(Option<Connector>);

    impl Drop for Reset {
        fn drop(&mut self) {
            CONNECTOR.replace(self.0.take());
        }
    }

    let _reset = Reset(CONNECTOR.replace(Some(Rc::new(connector))));
    operation()
}

#[test]
fn a_connection_error_keeps_its_type_through_the_bind_entry_point() {
    use crate::internal::config::identity::ldap::config::Config;
    use std::io::{Error, ErrorKind};

    let config = Config::default();
    let error = with_connector(
        |_| Err(Error::new(ErrorKind::ConnectionRefused, "directory unavailable").into()),
        || config.bind("backup-job", "session-password"),
    )
    .unwrap_err();

    assert_eq!(error.downcast_ref::<Error>().unwrap().kind(), ErrorKind::ConnectionRefused);
}

#[test]
fn a_disabled_directory_never_opens_a_live_session() {
    let config = xldap::Config::default();
    let error = super::open(&config).err().unwrap();
    assert_eq!(error.to_string(), "ldap is not configured");
}

#[test]
fn the_live_session_reports_a_closed_connection_for_each_directory_operation() {
    use super::ldap;

    let mut config = xldap::Config {
        enabled: true,
        server_addr: "directory.example.org:636".into(),
        lookup_bind_dn: "cn=service,dc=example,dc=org".into(),
        lookup_bind_password: "lookup-password".into(),
        user_dn_search_base_dist_name: "ou=People,dc=example,dc=org".into(),
        user_dn_search_filter: "(uid=%s)".into(),
        group_search_base_dist_name: "ou=Groups,dc=example,dc=org".into(),
        group_search_filter: "(member=%d)".into(),
        ..Default::default()
    };
    assert!(config.validate_offline().is_ok());
    let mut session = super::live_session(ldap::Conn::default());
    let dn = "uid=backup,ou=People,dc=example,dc=org";
    let base_search = ldap::SearchRequest {
        base_dn: dn.into(),
        scope: ldap::SCOPE_BASE_OBJECT,
        filter: "(objectClass=*)".into(),
        ..Default::default()
    };
    for error in [
        session.lookup_bind(&config).unwrap_err(),
        session.bind(dn, "login-password").unwrap_err(),
        session.lookup_username(&config, "backup").unwrap_err(),
        session.lookup_dn(dn, &[]).unwrap_err(),
        session.groups(&config, "backup", dn).unwrap_err(),
        session.search_entries(&base_search).unwrap_err(),
    ] {
        assert!(error.to_string().contains("connection closed"), "{error:#}");
    }
}
