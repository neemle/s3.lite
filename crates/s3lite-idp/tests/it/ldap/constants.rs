use crate::common::{cfg, clean, env_with, without_defaults};
use crate::fake::Server;
use crate::testdir;
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::ldap;
use s3lite_idp::internal::config::identity::ldap::is_auth_error;
use std::collections::HashMap;
use std::time::Duration;

pub(super) const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";
