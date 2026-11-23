use s3lite_services::cmd::*;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{Setup, TestServer};
use s3lite_services::admin_types::SRSvcAccCreate;
use s3lite_services::internal::auth;
use s3lite_testkit::ldap_server::fake::{Dir, Op};
use s3lite_testkit::ldap_server::standard_directory;
use s3lite_testkit::ldap_server::standard_directory::{ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use std::collections::HashMap;
use s3lite_time::Timestamp;
use std::time::Duration;

pub(super) const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

pub(super) const CAROL: &str = "uid=carol,ou=people,dc=example,dc=org";

pub(super) const DAVE: &str = "uid=dave,ou=people,dc=example,dc=org";

pub(super) const ERIN: &str = "uid=erin,ou=people,dc=example,dc=org";

pub(super) const ADMINS: &str = "cn=admins,ou=groups,dc=example,dc=org";

pub(super) const DEVS: &str = "cn=devs,ou=groups,dc=example,dc=org";

pub(super) const STALE_GROUP: &str = "cn=stale,ou=groups,dc=example,dc=org";
