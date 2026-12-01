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
