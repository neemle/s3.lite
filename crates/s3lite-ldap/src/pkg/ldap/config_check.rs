use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;
use crate::pkg::ldap::constants::{ATTR_DELIMITER, CONFIG_OK, CONNECTION_PARAM_MISCONFIGURED, CONNECTIVITY_ERROR, CONNECT_SUGGESTION, DN_DELIMITER, GROUP_SEARCH_PARAMS_MISCONFIGURED, LOOKUP_BIND_ERROR, USER_SEARCH_PARAMS_MISCONFIGURED};
use crate::pkg::ldap::dn_search::{failure, lookup_bind_failure, parse_base_d_ns, split_and_trim};
use crate::pkg::ldap::validate_dn::{check_for_dn_overlaps, compile_filter_expression, validate_attributes};
use crate::pkg::ldap::validation::Validation;
use crate::pkg::ldap::config::Config;

impl Config {
/// Validate validates the LDAP configuration. It can be called with any subset of configuration parameters
    /// provided by the user - it will return information on what needs to be done to fix the problem if any.
    ///
    /// This function updates the UserDNSearchBaseDistNames and GroupSearchBaseDistNames fields of the Config -
    /// however this an idempotent operation.
    pub fn ensure_valid(&mut self) -> Validation {
        self.validate(false)
    }

/// ValidateOffline validates the LDAP configuration without connecting to the LDAP server. It is used to
    /// validate the configuration when the server is not reachable.
    pub fn validate_offline(&mut self) -> Validation {
        self.validate(true)
    }

// checkConnectionParams - the address and the SRV record name must be usable.
    pub(super) fn check_connection_params(&self) -> Option<Validation> {
        if self.server_addr == "" {
            return Some(Validation::of(CONNECTION_PARAM_MISCONFIGURED, "Address is empty", "Set a server address."));
        }

        if self.srv_record_name != "" && !matches!(self.srv_record_name.as_str(), "ldap" | "ldaps" | "on") {
            return Some(Validation::of(
                CONNECTION_PARAM_MISCONFIGURED,
                "SRV Record Name is invalid",
                "If given, SRV Record Name must be one of \"ldap\", \"ldaps\" or \"on\".\n    Please refer to documentation for more details",
            ));
        }
        None
    }

pub(super) fn validate(&mut self, offline: bool) -> Validation {
        if !self.enabled {
            return Validation { result: CONFIG_OK, detail: "Config is not enabled".to_string(), ..Default::default() };
        }
        if let Some(failure) = self.check_connection_params() {
            return failure;
        }

        let mut connection: Option<goldap::Conn> = None;
        if !offline {
            match self.open_connection() {
                Ok(established) => connection = Some(established),
                Err(error) => {
                    let detail = format!("Could not connect to LDAP server: {}", error);
                    return failure(CONNECTIVITY_ERROR, detail, &error, CONNECT_SUGGESTION);
                }
            }
        }
        // defer conn.Close()
        let res = self.validate_with_conn(offline, connection.as_mut());
        if let Some(active) = connection.as_mut() {
            let _ = active.close();
        }
        res
    }

pub(super) fn validate_with_conn(&mut self, offline: bool, mut connection: Option<&mut goldap::Conn>) -> Validation {
        if self.lookup_bind_dn == "" {
            return Validation::of(LOOKUP_BIND_ERROR, "Lookup Bind UserDN not specified", "Specify LDAP service account credentials for performing lookups.");
        }
        if !offline
            && let Err(error) = self.lookup_bind(connection.as_deref_mut().unwrap())
        {
            return lookup_bind_failure(&error);
        }

        // Validate User Lookup parameters
        if let Some(failure) = self.check_user_search(offline, connection.as_deref_mut()) {
            return failure;
        }
        // If group lookup is not configured, it's ok.
        if (self.group_search_base_dist_name != "" || self.group_search_filter != "")
            && let Some(failure) = self.check_group_search(offline, connection)
        {
            return failure;
        }

        Validation { result: CONFIG_OK, ..Default::default() }
    }

pub(super) fn check_user_search(&mut self, offline: bool, connection: Option<&mut goldap::Conn>) -> Option<Validation> {
        self.check_user_base_d_ns(offline, connection).or_else(|| self.check_user_attributes()).or_else(|| self.check_user_filter())
    }

pub(super) fn check_user_base_d_ns(&mut self, offline: bool, connection: Option<&mut goldap::Conn>) -> Option<Validation> {
        let user_base_dn_list = split_and_trim(&self.user_dn_search_base_dist_name, DN_DELIMITER);
        match parse_base_d_ns(offline, connection, &user_base_dn_list) {
            Ok(names) => self.user_dn_search_base_dist_names = names,
            Err(error) => {
                self.user_dn_search_base_dist_names = Vec::new();
                return Some(Validation::of(
                    USER_SEARCH_PARAMS_MISCONFIGURED,
                    format!("UserDN search base DN failed to validate/parse: {}", error),
                    "Set the UserDN search base to a valid DN - e.g. as returned by an LDAP search",
                ));
            }
        }
        if self.user_dn_search_base_dist_names.len() == 0 {
            return Some(Validation::of(
                USER_SEARCH_PARAMS_MISCONFIGURED,
                "UserDN search base is empty",
                "Set the UserDN search base to the DN of the directory subtree where users are present",
            ));
        }

        // Validate that BaseDNs represent non-overlapping subtrees.
        let (ancestor, descendant) = check_for_dn_overlaps(&self.user_dn_search_base_dist_names);
        if ancestor != "" {
            return Some(Validation::of(
                USER_SEARCH_PARAMS_MISCONFIGURED,
                format!("User Search Base DN `{}` is an ancestor of `{}`", ancestor, descendant),
                "No two base DNs may overlap - please remove one of them",
            ));
        }
        None
    }

pub(super) fn check_user_attributes(&mut self) -> Option<Validation> {
        let user_dn_attributes = split_and_trim(&self.user_dn_attributes, ATTR_DELIMITER);
        // Check that the attributes are valid.
        if let Err(error) = validate_attributes(&user_dn_attributes) {
            return Some(Validation::of(
                USER_SEARCH_PARAMS_MISCONFIGURED,
                format!("UserDN attributes `{}` are invalid: {}", self.user_dn_attributes, error),
                "Ensure that the attribute names are valid LDAP short names of attributes (not OIDs)",
            ));
        }
        self.user_dn_attributes_list = user_dn_attributes;
        None
    }

pub(super) fn check_user_filter(&self) -> Option<Validation> {
        if self.user_dn_search_filter == "" {
            return Some(Validation::of(
                USER_SEARCH_PARAMS_MISCONFIGURED,
                "UserDN search filter is empty",
                "Set the UserDN search filter template:\n    Use \"%s\" - it will be replaced by the login user name and sent to the LDAP server.\n    For example: \"(uid=%s)\"",
            ));
        }
        if self.user_dn_search_filter.contains("%d") {
            return Some(Validation::of(
                USER_SEARCH_PARAMS_MISCONFIGURED,
                "User DN search filter contains `%d`",
                "User DN search filter is a template where \"%s\" is replaced by the login username.\n    \"%d\" is not supported here.\n    Please provide a search filter containing \"%s\"",
            ));
        }
        if !self.user_dn_search_filter.contains("%s") {
            return Some(Validation::of(
                USER_SEARCH_PARAMS_MISCONFIGURED,
                "User DN search filter does not contain `%s`",
                "During login, the user's DN is looked up using the search filter template:\n    \"%s\" gets replaced by the given username - it must be used.\n    Enter an LDAP search filter containing \"%s\"",
            ));
        }

        // Check that the LDAP filter compiles.
        let error = compile_filter_expression(&self.user_dn_search_filter).err()?;
        Some(Validation::of(
            USER_SEARCH_PARAMS_MISCONFIGURED,
            format!("User DN search filter `{}` failed to compile: {}", self.user_dn_search_filter, error),
            "Ensure that the User DN search filter is valid",
        ))
    }

// checkGroupSearch - validates the group search parameters.
    pub(super) fn check_group_search(&mut self, offline: bool, connection: Option<&mut goldap::Conn>) -> Option<Validation> {
        self.check_group_base_d_ns(offline, connection).or_else(|| self.check_group_filter())
    }

pub(super) fn check_group_base_d_ns(&mut self, offline: bool, connection: Option<&mut goldap::Conn>) -> Option<Validation> {
        let group_base_dn_list = split_and_trim(&self.group_search_base_dist_name, DN_DELIMITER);
        match parse_base_d_ns(offline, connection, &group_base_dn_list) {
            Ok(names) => self.group_search_base_dist_names = names,
            Err(error) => {
                self.group_search_base_dist_names = Vec::new();
                return Some(Validation::of(
                    GROUP_SEARCH_PARAMS_MISCONFIGURED,
                    format!("Group Search Base DN failed to parse: {}", error),
                    "Set the Group Search Base DN to a valid DN - e.g. as returned by an LDAP search",
                ));
            }
        }
        if self.group_search_base_dist_names.len() == 0 {
            return Some(Validation::of(
                GROUP_SEARCH_PARAMS_MISCONFIGURED,
                "Group Search Base DN is required.",
                "Since you entered a value for the Group Search Filter - enter a value for the Group Search Base DN too:\n    Enter this value as the DN of the subtree where groups will be found.",
            ));
        }

        // Validate that BaseDNs represent non-overlapping subtrees.
        let (ancestor, descendant) = check_for_dn_overlaps(&self.group_search_base_dist_names);
        if ancestor != "" {
            return Some(Validation::of(
                GROUP_SEARCH_PARAMS_MISCONFIGURED,
                format!("Group Search Base DN `{}` is an ancestor of `{}`", ancestor, descendant),
                "No two base DNs may overlap - please remove one of them",
            ));
        }
        None
    }

pub(super) fn check_group_filter(&self) -> Option<Validation> {
        if self.group_search_filter == "" {
            return Some(Validation::of(
                GROUP_SEARCH_PARAMS_MISCONFIGURED,
                "Group Search Filter is required.",
                "Since you entered a value for the Group Search Base DN - enter a value for the Group Search Filter too. This is a template where, before the query is sent to the server:\n    \"%s\" is replaced with the login username;\n    \"%d\" is replaced with the DN of the login user.\n    For example: \"(&(objectclass=groupOfNames)(memberUid=%s))\"",
            ));
        }

        if !self.group_search_filter.contains("%d") && !self.group_search_filter.contains("%s") {
            return Some(Validation::of(
                GROUP_SEARCH_PARAMS_MISCONFIGURED,
                "GroupSearchFilter must contain at least one of \"%s\" or \"%d\"",
                "During group membership lookup the group search filter template is used:\n    \"%s\" gets replaced by the given username, and\n    \"%d\" gets replaced by the user's DN.\n    Either one is needed to find only groups that the user is a member of.\n    Enter an LDAP search filter template using at least one of these.",
            ));
        }

        // Check that the LDAP filter compiles.
        let error = compile_filter_expression(&self.group_search_filter).err()?;
        Some(Validation::of(
            GROUP_SEARCH_PARAMS_MISCONFIGURED,
            format!("Group DN search filter `{}` failed to compile: {}", self.group_search_filter, error),
            "Ensure that the Group DN search filter is valid",
        ))
    }
}
