use crate::internal::pkg::go_ldap as ldap;
use crate::internal::pkg::ldap as xldap;
use crate::prelude::Result;
use crate::internal::config::identity::ldap::config::{Config, MAX_LDAP_EXPIRY, MIN_LDAP_EXPIRY};
use anyhow::anyhow;
use std::collections::HashMap;
use std::time::Duration;
use crate::internal::auth;
use crate::s3_client::pkg::set;
use crate::internal::config::identity::ldap::ldap::user_error::{is_user_dn_missing, is_user_dn_not_found_error, wrap_auth_error};

impl Config {
    /// Bind - binds to ldap, searches LDAP and returns the distinguished name of the
    /// user and the list of groups.
    pub fn bind(&self, username: &str, password: &str) -> Result<(xldap::DNSearchResult, Vec<String>)> {
        let mut connection = self.ldap.open_connection()?;
        // defer conn.Close()

        // Bind to the lookup user account
        self.ldap.lookup_bind(&mut connection)?;

        // Lookup user DN
        let lookup_result = match self.ldap.lookup_username(&mut connection, username) {
            Ok(lookup) => lookup,
            Err(error) => {
                let err_ret = anyhow!("Unable to find user DN: {}", error);
                if is_user_dn_not_found_error(&error) {
                    return Err(wrap_auth_error(err_ret));
                }
                return Err(err_ret);
            }
        };

        // Authenticate the user credentials.
        if let Err(error) = connection.bind(&lookup_result.actual_dn, password) {
            let err_ret = anyhow!("LDAP auth failed for DN {}: {}", lookup_result.actual_dn, error);
            return Err(wrap_auth_error(err_ret));
        }

        // Bind to the lookup user account again to perform group search.
        self.ldap.lookup_bind(&mut connection)?;

        // User groups lookup.
        let groups = self.ldap.search_for_user_groups(&mut connection, username, &lookup_result.actual_dn)?;

        Ok((lookup_result, groups))
    }

    /// GetExpiryDuration - return parsed expiry duration.
    pub fn get_expiry_duration(&self, dsecs: &str) -> Result<Duration> {
        if dsecs == "" {
            return Ok(self.sts_expiry_duration);
        }

        let seconds: i64 = match dsecs.parse::<i64>() {
            Ok(seconds) => seconds,
            Err(_) => return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry)),
        };

        let dur = Duration::from_secs(seconds as u64);

        if dur < MIN_LDAP_EXPIRY || dur > MAX_LDAP_EXPIRY {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry));
        }
        Ok(dur)
    }

    /// ParsesAsDN determines if the given string could be a valid DN based on
    /// parsing alone.
    pub fn parses_as_dn(&self, dn: &str) -> bool {
        ldap::parse_dn(dn).is_ok()
    }

    /// IsLDAPUserDN determines if the given string could be a user DN from LDAP.
    pub fn is_ldap_user_dn(&self, user: &str) -> bool {
        let Ok(udn) = ldap::parse_dn(user) else {
            return false;
        };
        for base_dn in self.ldap.get_user_dn_search_base_dist_names() {
            if base_dn.parsed.ancestor_of(&udn) {
                return true;
            }
        }
        false
    }

    /// IsLDAPGroupDN determines if the given string could be a group DN from LDAP.
    pub fn is_ldap_group_dn(&self, group: &str) -> bool {
        let Ok(gdn) = ldap::parse_dn(group) else {
            return false;
        };
        for base_dn in self.ldap.get_group_search_base_dist_names() {
            if base_dn.parsed.ancestor_of(&gdn) {
                return true;
            }
        }
        false
    }

    /// GetNonEligibleUserDistNames - find user accounts (DNs) that are no longer
    /// present in the LDAP server or do not meet filter criteria anymore
    pub fn get_non_eligible_user_dist_names(&self, user_dist_names: &[String]) -> Result<Vec<String>> {
        let mut connection = self.ldap.open_connection()?;
        // defer conn.Close()

        // Bind to the lookup user account
        self.ldap.lookup_bind(&mut connection)?;

        // Evaluate the filter again with generic wildcard instead of specific values
        let filter = self.ldap.user_dn_search_filter.replace("%s", "*");

        let mut non_existent_users: Vec<String> = vec![];
        for dn in user_dist_names {
            if is_user_dn_missing(&mut connection, dn, &filter)? {
                // DN was not found - this means this user account is expired.
                let ndn = ldap::parse_dn(dn)?;
                non_existent_users.push(ndn.string());
            }
        }
        Ok(non_existent_users)
    }

    /// LookupGroupMemberships - for each DN finds the set of LDAP groups they are a
    /// member of.
    pub fn lookup_group_memberships(&self, user_dist_names: &[String], user_dn_to_username_map: &HashMap<String, String>) -> Result<HashMap<String, set::StringSet>> {
        let mut connection = self.ldap.open_connection()?;
        // defer conn.Close()

        // Bind to the lookup user account
        self.ldap.lookup_bind(&mut connection)?;

        let mut res: HashMap<String, set::StringSet> = HashMap::with_capacity(user_dist_names.len());
        for user_dist_name in user_dist_names {
            let username = user_dn_to_username_map.get(user_dist_name).cloned().unwrap_or_default();
            let groups = self.ldap.search_for_user_groups(&mut connection, &username, user_dist_name)?;
            res.insert(user_dist_name.clone(), set::create_string_set(groups));
        }

        Ok(res)
    }

    /// QuickNormalizeDN - normalizes the given DN without checking if it is valid or
    /// exists in the LDAP directory. Returns input if error
    pub fn quick_normalize_dn(&self, dn: &str) -> String {
        if let Ok(norm_dn) = xldap::normalize_dn(dn) {
            return norm_dn;
        }
        dn.to_string()
    }

    /// DecodeDN - denormalizes the given DN by unescaping any escaped characters.
    /// Returns input if error
    pub fn decode_dn(&self, dn: &str) -> String {
        if let Ok(decoded_dn) = xldap::decode_dn(dn) {
            return decoded_dn;
        }
        dn.to_string()
    }
}
