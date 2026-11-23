use crate::internal::pkg::go_ldap as ldap;
use crate::internal::pkg::ldap as xldap;
use crate::prelude::{Error, Result};
use crate::internal::config::identity::ldap::config::{Config, MAX_LDAP_EXPIRY, MIN_LDAP_EXPIRY};
use anyhow::anyhow;
use std::collections::HashMap;
use std::time::Duration;
use crate::internal::auth;
use crate::s3_client::pkg::set;
use crate::internal::config::identity::ldap::ldap::user_error::{is_user_dn_missing, is_user_dn_not_found_error, wrap_auth_error};

impl Config {
/// LookupUserDN searches for the full DN and groups of a given short/login
    /// username.
    pub fn lookup_user_dn(&self, username: &str) -> Result<(xldap::DNSearchResult, Vec<String>)> {
        let mut connection = self.ldap.open_connection()?;
        // defer conn.Close() -- closed on Drop

        // Bind to the lookup user account
        self.ldap.lookup_bind(&mut connection)?;

        // Lookup user DN
        let lookup_res = match self.ldap.lookup_username(&mut connection, username) {
            Ok(lookup) => lookup,
            Err(error) => {
                let err_ret = anyhow!("Unable to find user DN: {}", error);
                return Err(err_ret);
            }
        };

        let groups = self.ldap.search_for_user_groups(&mut connection, username, &lookup_res.actual_dn)?;

        Ok((lookup_res, groups))
    }

/// GetValidatedDNForUsername checks if the given username exists in the LDAP directory.
    /// The given username could be just the short "login" username or the full DN.
    ///
    /// When the username/DN is found, the full DN returned by the **server** is
    /// returned, otherwise the returned string is empty. The value returned here is
    /// the value sent by the LDAP server and is used in s3.lite as the server performs
    /// LDAP specific normalization (including Unicode normalization).
    ///
    /// If the user is not found, err = nil, otherwise, err != nil.
    pub fn get_validated_dn_for_username(&self, username: &str) -> Result<Option<xldap::DNSearchResult>> {
        let mut connection = self.ldap.open_connection()?;
        // defer conn.Close()

        // Bind to the lookup user account
        self.ldap.lookup_bind(&mut connection)?;

        // Check if the passed in username is a valid DN.
        if !self.parses_as_dn(username) {
            // We consider it as a login username and attempt to check it exists in
            // the directory.
            return self.lookup_login_name(&mut connection, username);
        }

        // Since the username parses as a valid DN, check that it exists and is
        // under a configured base DN in the LDAP directory.
        let (valid_dn, is_under_base_dn) = self.get_validated_user_dn(&mut connection, username)?;
        if !is_under_base_dn {
            // Not under any configured base DN, so treat as not found.
            return Ok(None);
        }
        Ok(valid_dn)
    }

// lookupLoginName - the user of a login (short) username; None if the directory has no such user.
    fn lookup_login_name(&self, connection: &mut ldap::Conn, username: &str) -> Result<Option<xldap::DNSearchResult>> {
        match self.ldap.lookup_username(connection, username) {
            Ok(lookup) => Ok(Some(lookup)),
            Err(error) if is_user_dn_not_found_error(&error) => Ok(None),
            Err(error) => Err(anyhow!("Unable to find user DN: {}", error)),
        }
    }

/// GetValidatedUserDN validates the given user DN. Will error out if conn is nil. The returned
    /// boolean is true iff the user DN is found under one of the LDAP user base DNs.
    pub fn get_validated_user_dn(&self, connection: &mut ldap::Conn, user_dn: &str) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        self.get_validated_dn_under_base_dn(connection, user_dn,
            &self.ldap.get_user_dn_search_base_dist_names(), &self.ldap.get_user_dn_attributes_list())
    }

/// GetValidatedGroupDN validates the given group DN. If conn is nil, creates a
    /// connection. The returned boolean is true iff the group DN is found under one
    /// of the configured LDAP base DNs.
    pub fn get_validated_group_dn(&self, connection: Option<&mut ldap::Conn>, group_dn: &str) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        let mut own_conn: ldap::Conn;
        let connection: &mut ldap::Conn = match connection {
            Some(existing) => existing,
            None => {
                own_conn = self.ldap.open_connection()?;
                // defer conn.Close()

                // Bind to the lookup user account
                self.ldap.lookup_bind(&mut own_conn)?;
                &mut own_conn
            }
        };

        self.get_validated_dn_under_base_dn(connection, group_dn,
            &self.ldap.get_group_search_base_dist_names(), &[])
    }

/// GetValidatedDNUnderBaseDN checks if the given DN exists in the LDAP
    /// directory.
    ///
    /// The `NormDN` value returned here in the search result may not be equal to the
    /// input DN, as LDAP equality is not a simple Golang string equality. However,
    /// we assume the value returned by the LDAP server is canonical. Additionally,
    /// the attribute type names in the DN are lower-cased.
    ///
    /// Return values:
    ///
    /// If the DN is found, the normalized (string) value and any requested
    /// attributes are returned and error is nil.
    ///
    /// If the DN is not found, a nil result and error are returned.
    ///
    /// The returned boolean is true iff the DN is found under one of the LDAP
    /// subtrees listed in `baseDNList`.
    pub(crate) fn get_validated_dn_under_base_dn(&self, connection: &mut ldap::Conn, dn: &str, base_dn_list: &[xldap::BaseDNInfo], attributes: &[String]) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        if base_dn_list.len() == 0 {
            return Err(anyhow!("no Base DNs given"));
        }

        // Check that DN exists in the LDAP directory.
        let search_res = match xldap::lookup_dn(connection, dn, attributes) {
            Ok(search) => search,
            Err(error) => return Err(anyhow!("Error looking up DN {}: {}", dn, error)),
        };
        let Some(search_res) = search_res else {
            return Ok((None, false));
        };

        // Check that the DN is under a configured base DN in the LDAP
        // directory.
        let is_under_base_dn = base_dn_list.iter().any(|base_dn| base_dn.parsed.ancestor_of(&search_res.parsed));
        Ok((Some(search_res), is_under_base_dn))
    }

/// GetValidatedDNWithGroups - Gets validated DN from given DN or short username
    /// and returns the DN and the groups the user is a member of.
    ///
    /// If username is required in group search but a DN is passed, no groups are
    /// returned.
    pub fn get_validated_dn_with_groups(&self, username: &str) -> Result<Option<(xldap::DNSearchResult, Vec<String>)>> {
        let mut connection = self.ldap.open_connection()?;
        // defer conn.Close()

        // Bind to the lookup user account
        self.ldap.lookup_bind(&mut connection)?;

        // Check if the passed in username is a valid DN.
        let (lookup_res, short_username) = if !self.parses_as_dn(username) {
            // We consider it as a login username and attempt to check it exists in
            // the directory.
            let Some(lookup) = self.lookup_login_name(&mut connection, username)? else {
                return Ok(None);
            };
            (lookup, username)
        } else {
            // Since the username parses as a valid DN, check that it exists and is
            // under a configured base DN in the LDAP directory.
            let (Some(lookup), true) = self.get_validated_user_dn(&mut connection, username)? else {
                // Go: fmt.Errorf("Unable to find user DN: %w", err) with err == nil
                return Err(anyhow!("Unable to find user DN: %!w(<nil>)"));
            };
            (lookup, "")
        };

        let groups = self.ldap.search_for_user_groups(&mut connection, short_username, &lookup_res.actual_dn)?;
        Ok(Some((lookup_res, groups)))
    }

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
