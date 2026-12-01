use crate::internal::pkg::go_ldap as ldap;
use crate::internal::pkg::ldap as xldap;
use crate::prelude::Result;
use crate::internal::config::identity::ldap::config::Config;
use anyhow::anyhow;
use crate::internal::config::identity::ldap::ldap::user_error::is_user_dn_not_found_error;
use super::directory::{self, Session};

impl Config {
    /// LookupUserDN searches for the full DN and groups of a given short/login
    /// username.
    pub fn lookup_user_dn(&self, username: &str) -> Result<(xldap::DNSearchResult, Vec<String>)> {
        let mut connection = directory::open(&self.ldap)?;
        // defer conn.Close() -- closed on Drop

        // Bind to the lookup user account
        connection.lookup_bind(&self.ldap)?;

        // Lookup user DN
        let lookup_res = match connection.lookup_username(&self.ldap, username) {
            Ok(lookup) => lookup,
            Err(error) => {
                let err_ret = anyhow!("Unable to find user DN: {}", error);
                return Err(err_ret);
            }
        };

        let groups = connection.groups(&self.ldap, username, &lookup_res.actual_dn)?;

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
        let mut connection = directory::open(&self.ldap)?;
        // defer conn.Close()

        // Bind to the lookup user account
        connection.lookup_bind(&self.ldap)?;

        // Check if the passed in username is a valid DN.
        if !self.parses_as_dn(username) {
            // We consider it as a login username and attempt to check it exists in
            // the directory.
            return self.lookup_login_name(&mut *connection, username);
        }

        // Since the username parses as a valid DN, check that it exists and is
        // under a configured base DN in the LDAP directory.
        let (valid_dn, is_under_base_dn) = self.get_validated_user_dn_in(&mut *connection, username)?;
        if !is_under_base_dn {
            // Not under any configured base DN, so treat as not found.
            return Ok(None);
        }
        Ok(valid_dn)
    }

    // lookupLoginName - the user of a login (short) username; None if the directory has no such user.
    fn lookup_login_name(&self, connection: &mut dyn Session, username: &str) -> Result<Option<xldap::DNSearchResult>> {
        match connection.lookup_username(&self.ldap, username) {
            Ok(lookup) => Ok(Some(lookup)),
            Err(error) if is_user_dn_not_found_error(&error) => Ok(None),
            Err(error) => Err(anyhow!("Unable to find user DN: {}", error)),
        }
    }

    /// GetValidatedUserDN validates the given user DN. Will error out if conn is nil. The returned
    /// boolean is true iff the user DN is found under one of the LDAP user base DNs.
    pub fn get_validated_user_dn(&self, connection: &mut ldap::Conn, user_dn: &str) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        self.get_validated_user_dn_in(connection, user_dn)
    }

    fn get_validated_user_dn_in(&self, connection: &mut dyn Session, user_dn: &str) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        self.get_validated_dn_under_base_dn(connection, user_dn,
            &self.ldap.get_user_dn_search_base_dist_names(), &self.ldap.get_user_dn_attributes_list())
    }

    /// GetValidatedGroupDN validates the given group DN. If conn is nil, creates a
    /// connection. The returned boolean is true iff the group DN is found under one
    /// of the configured LDAP base DNs.
    pub fn get_validated_group_dn(&self, connection: Option<&mut ldap::Conn>, group_dn: &str) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        let mut own_conn;
        let connection: &mut dyn Session = match connection {
            Some(existing) => existing,
            None => {
                own_conn = directory::open(&self.ldap)?;
                // defer conn.Close()

                // Bind to the lookup user account
                own_conn.lookup_bind(&self.ldap)?;
                &mut *own_conn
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
    fn get_validated_dn_under_base_dn(&self, connection: &mut dyn Session, dn: &str, base_dn_list: &[xldap::BaseDNInfo], attributes: &[String]) -> Result<(Option<xldap::DNSearchResult>, bool)> {
        if base_dn_list.len() == 0 {
            return Err(anyhow!("no Base DNs given"));
        }

        // Check that DN exists in the LDAP directory.
        let search_res = match connection.lookup_dn(dn, attributes) {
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
        let mut connection = directory::open(&self.ldap)?;
        // defer conn.Close()

        // Bind to the lookup user account
        connection.lookup_bind(&self.ldap)?;

        // Check if the passed in username is a valid DN.
        let (lookup_res, short_username) = if !self.parses_as_dn(username) {
            // We consider it as a login username and attempt to check it exists in
            // the directory.
            let Some(lookup) = self.lookup_login_name(&mut *connection, username)? else {
                return Ok(None);
            };
            (lookup, username)
        } else {
            // Since the username parses as a valid DN, check that it exists and is
            // under a configured base DN in the LDAP directory.
            let (Some(lookup), true) = self.get_validated_user_dn_in(&mut *connection, username)? else {
                // Go: fmt.Errorf("Unable to find user DN: %w", err) with err == nil
                return Err(anyhow!("Unable to find user DN: %!w(<nil>)"));
            };
            (lookup, "")
        };

        let groups = connection.groups(&self.ldap, short_username, &lookup_res.actual_dn)?;
        Ok(Some((lookup_res, groups)))
    }
}
