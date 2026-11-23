use crate::cmd::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::internal::config;
use crate::admin_types;
use crate::pkg::{ldap, policy};
use crate::s3_client::pkg::set;

/// The identity providers whose configs the admin API serves.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IdpKind {
    OpenId,
    Ldap,
}

impl IdpKind {
/// The provider of a config type of a route, none for a type that is no identity provider.
    pub(super) fn of(config_type: &str) -> Option<IdpKind> {
        match config_type {
            admin_types::OPENID_IDP_CFG => Some(IdpKind::OpenId),
            admin_types::LDAPIDP_CFG => Some(IdpKind::Ldap),
            _ => None,
        }
    }

/// The name of the config type in the routes and the replies.
    pub fn name(self) -> &'static str {
        match self {
            IdpKind::OpenId => admin_types::OPENID_IDP_CFG,
            IdpKind::Ldap => admin_types::LDAPIDP_CFG,
        }
    }

/// The config sub-system of the provider.
    pub fn sub_sys(self) -> &'static str {
        match self {
            IdpKind::OpenId => admin_types::IDENTITY_OPEN_ID_SUB_SYS,
            IdpKind::Ldap => admin_types::IDENTITY_LDAP_SUB_SYS,
        }
    }
}
