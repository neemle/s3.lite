use crate::cmd::*;
use crate::prelude::*;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use s3lite_ctx::Ctx;
use crate::internal::config;
use crate::pkg::policy;
use crate::admin_types;
use crate::internal::config::{etcd, storageclass};
use crate::internal::config::identity::openid;

#[derive(Debug)]
pub(crate) struct BadConfigErr {
    pub err: Error,
}

impl BadConfigErr {
// Error - return the error message
    pub fn error(&self) -> String {
        self.err.to_string()
    }
}

impl std::fmt::Display for BadConfigErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BadConfigErr {}
