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

#[derive(Default)]
pub(crate) struct SetConfigResult {
    pub cfg: config::Config,
    pub sub_sys: String,
    pub dynamic: bool,
}
