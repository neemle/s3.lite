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

/// A node whose IAM takes its users from the directory server that stays up with it.
pub(super) struct DirectoryNode {
    pub(super) server: TestServer,
    pub(super) directory: LdapServer,
}
