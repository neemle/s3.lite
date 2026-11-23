//! IAM against a directory (LDAP): the validation and normalization of the DNs of service accounts and policy mappings that
//! are imported, what a directory that cannot be asked does to them, and what a node does to the credentials of the
//! directory users it holds when it starts: the users that left the directory lose their credentials, the groups of the
//! others are refreshed.

mod constants;
mod directory_mappings;
mod groups_that;
mod directory_node;
mod logins;

use constants::{ADMINS, CAROL, DAVE, DEVS, ERIN, GROUP_FILTER, STALE_GROUP};
use directory_mappings::{directory_without_carol, etcd_with_directory_accounts, identity_line, mapped, start_refreshing_node};
use directory_node::{DirectoryNode};
use logins::{Logins};
