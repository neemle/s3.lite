use crate::internal::pkg::{go_ldap as ldap, ldap as xldap};
use crate::prelude::Result;

pub(super) trait Session {
    fn lookup_bind(&mut self, config: &xldap::Config) -> Result<()>;
    fn bind(&mut self, dn: &str, password: &str) -> Result<()>;
    fn lookup_username(&mut self, config: &xldap::Config, username: &str) -> Result<xldap::DNSearchResult>;
    fn lookup_dn(&mut self, dn: &str, attributes: &[String]) -> Result<Option<xldap::DNSearchResult>>;
    fn groups(&mut self, config: &xldap::Config, username: &str, dn: &str) -> Result<Vec<String>>;
    fn search_entries(&mut self, request: &ldap::SearchRequest) -> Result<ldap::SearchResult>;
}

impl Session for ldap::Conn {
    fn lookup_bind(&mut self, config: &xldap::Config) -> Result<()> {
        config.lookup_bind(self)
    }

    fn bind(&mut self, dn: &str, password: &str) -> Result<()> {
        ldap::Conn::bind(self, dn, password)
    }

    fn lookup_username(&mut self, config: &xldap::Config, username: &str) -> Result<xldap::DNSearchResult> {
        config.lookup_username(self, username)
    }

    fn lookup_dn(&mut self, dn: &str, attributes: &[String]) -> Result<Option<xldap::DNSearchResult>> {
        xldap::lookup_dn(self, dn, attributes)
    }

    fn groups(&mut self, config: &xldap::Config, username: &str, dn: &str) -> Result<Vec<String>> {
        config.search_for_user_groups(self, username, dn)
    }

    fn search_entries(&mut self, request: &ldap::SearchRequest) -> Result<ldap::SearchResult> {
        ldap::Conn::search_entries(self, request)
    }
}

pub(super) fn open(config: &xldap::Config) -> Result<Box<dyn Session>> {
    #[cfg(test)]
    if let Some(session) = tests::open(config) {
        return session;
    }

    config.open_connection().map(live_session)
}

fn live_session(connection: ldap::Conn) -> Box<dyn Session> {
    Box::new(connection)
}

#[cfg(test)]
#[path = "directory_tests.rs"]
pub(super) mod tests;
