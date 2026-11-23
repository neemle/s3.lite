use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use crate::server::TestServer;

/// A node whose IAM takes its users from the directory server that stays up with it.
pub(super) struct DirectoryNode {
    pub(super) server: TestServer,
    pub(super) directory: LdapServer,
}
