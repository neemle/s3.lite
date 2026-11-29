use crate::cmd::{AppState, global_root_cert_store};
use crate::internal::config;
use crate::pkg::{go_ldap::Conn, ldap::Config as ConnectionConfig};
use anyhow::{Error, Result};
use s3lite_idp::internal::config::identity::ldap as xldap;

type Lookup<'a> = dyn Fn(&mut config::Config, &AppState) -> (xldap::Config, Option<Error>) + 'a;

pub(super) struct LdapPort<'a> {
    pub(super) lookup: &'a Lookup<'a>,
    pub(super) open: &'a dyn Fn(&ConnectionConfig) -> Result<Conn>,
}

pub(super) const LIVE_LDAP: LdapPort<'static> = LdapPort {
    lookup: &lookup,
    open: &ConnectionConfig::open_connection,
};

fn lookup(config: &mut config::Config, app: &AppState) -> (xldap::Config, Option<Error>) {
    xldap::lookup(config, global_root_cert_store(app.host_ports()))
}
