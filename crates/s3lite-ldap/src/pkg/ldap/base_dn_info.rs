use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;

/// BaseDNInfo contains information about a base DN.
#[derive(Clone, Debug, Default)]
pub struct BaseDNInfo {
    /// User provided base DN.
    pub original: String,
    /// DN string returned by the LDAP server. This value is used as the canonical form of the DN.
    pub server_dn: String,
    /// Parsed DN (from `ServerDN` value, not `Original`; in offline validation from `Original`).
    pub parsed: goldap::DN,
}
