use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;

/// DNSearchResult contains the result of a DN search. The attibutes map may be empty if no attributes were requested
/// or if no attributes were found.
#[derive(Clone, Debug, Default)]
pub struct DNSearchResult {
    /// Normalized DN of the user.
    pub norm_dn: String,
    /// The parsed form of the DN (what `norm_dn` is the string of).
    pub parsed: goldap::DN,
    /// Actual DN of the user.
    pub actual_dn: String,
    /// Attributes of the user.
    pub attributes: HashMap<String, Vec<String>>,
}
