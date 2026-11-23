//! LDAP identity (`identity::ldap`): configuration lookup from KVS and environment, binds, DN validation, group
//! lookups and expiry rules, against the fake LDAP server of `s3lite-ldap`'s tests (shared through `#[path]`).

mod constants;
mod are_dn;
mod default_configuration;

pub use are_dn::{lines, lookup};

use constants::{GROUP_FILTER};
