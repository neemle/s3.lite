use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;

/// UserLookupResult returns the DN found for the test user and their group memberships.
#[derive(Clone, Debug, Default)]
pub struct UserLookupResult {
    pub dn: String,
    pub dn_attributes: HashMap<String, Vec<String>>,
    pub group_dn_memberships: Vec<String>,
}
