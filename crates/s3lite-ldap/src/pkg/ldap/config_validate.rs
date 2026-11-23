use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;
use crate::pkg::ldap::constants::{CONFIG_OK, CONNECTIVITY_ERROR, GROUP_MEMBERSHIPS_LOOKUP_ERROR, LOOKUP_CONNECT_SUGGESTION, USER_DN_LOOKUP_ERROR};
use crate::pkg::ldap::dn_search::{failure, lookup_bind_failure};
use crate::pkg::ldap::validation::Validation;
use crate::pkg::ldap::user_lookup_result::UserLookupResult;
use crate::pkg::ldap::config::Config;

impl Config {
/// ValidateLookup takes a test username and performs user and group lookup (if configured) and returns the
    /// result. It is to validate the LDAP configuration. The lookup is performed without requiring the password for
    /// the test user - and so can be used to test any LDAP user intending to use s3.lite.
    pub fn validate_lookup(&mut self, test_username: &str) -> (Option<UserLookupResult>, Validation) {
        if test_username == "" {
            return (None, Validation::of(USER_DN_LOOKUP_ERROR, "Provided username is empty", ""));
        }

        let result = self.ensure_valid();
        if !result.is_ok() {
            return (None, result);
        }

        let mut connection = match self.open_connection() {
            Ok(value) => value,
            Err(error) => {
                let detail = format!("Could not connect to LDAP server: {}", error);
                return (None, failure(CONNECTIVITY_ERROR, detail, &error, LOOKUP_CONNECT_SUGGESTION));
            }
        };
        let out = self.validate_lookup_conn(&mut connection, test_username);
        let _ = connection.close();
        out
    }

pub(super) fn validate_lookup_conn(&self, connection: &mut goldap::Conn, test_username: &str) -> (Option<UserLookupResult>, Validation) {
        if let Err(error) = self.lookup_bind(connection) {
            return (None, lookup_bind_failure(&error));
        }

        // Lookup the given username.
        let dn_result = match self.lookup_username(connection, test_username) {
            Ok(value) => value,
            Err(error) => {
                let detail = format!("Got an error when looking up user ({}) DN: {}", test_username, error);
                let suggestion = "Check if this is a temporary error and try again.\n    Perhaps there is an error in the user search filter or user search base DN.";
                return (None, failure(USER_DN_LOOKUP_ERROR, detail, &error, suggestion));
            }
        };

        // Lookup groups.
        let groups = match self.search_for_user_groups(connection, test_username, &dn_result.norm_dn) {
            Ok(value) => value,
            Err(error) => {
                let detail = format!("Got an error when looking up groups for user(=>{}, dn=>{}): {}", test_username, dn_result.norm_dn, error);
                let suggestion = "Check if this is a temporary error and try again.\n    Perhaps there is an error in the group search filter or group search base DN.";
                return (None, failure(GROUP_MEMBERSHIPS_LOOKUP_ERROR, detail, &error, suggestion));
            }
        };

        (
            Some(UserLookupResult { dn: dn_result.norm_dn, dn_attributes: dn_result.attributes, group_dn_memberships: groups }),
            Validation { result: CONFIG_OK, detail: "User lookup done.".to_string(), ..Default::default() },
        )
    }
}
