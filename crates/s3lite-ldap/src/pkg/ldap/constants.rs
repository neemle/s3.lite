use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;
use crate::pkg::ldap::result_kind::ResultKind;

// ---------------------------------------------------------------------------------------------
// DN helpers
// ---------------------------------------------------------------------------------------------

pub(super) const DN_DELIMITER: &str = ";";

pub(super) const ATTR_DELIMITER: &str = ",";

pub const CONFIG_OK: ResultKind = ResultKind("Config OK");

pub const CONNECTIVITY_ERROR: ResultKind = ResultKind("LDAP Server Connection Error");

pub const CONNECTION_PARAM_MISCONFIGURED: ResultKind = ResultKind("LDAP Server Connection Parameters Misconfigured");

pub const LOOKUP_BIND_ERROR: ResultKind = ResultKind("LDAP Lookup Bind Error");

pub const USER_SEARCH_PARAMS_MISCONFIGURED: ResultKind = ResultKind("User Search Parameters Misconfigured");

pub const GROUP_SEARCH_PARAMS_MISCONFIGURED: ResultKind = ResultKind("Group Search Parameters Misconfigured");

pub const USER_DN_LOOKUP_ERROR: ResultKind = ResultKind("User DN Lookup Error");

pub const GROUP_MEMBERSHIPS_LOOKUP_ERROR: ResultKind = ResultKind("Group Memberships Lookup Error");

// ---------------------------------------------------------------------------------------------
// Validation (validation.go)
// ---------------------------------------------------------------------------------------------

pub(super) static VALID_ATTRIBUTE_REGEX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-zA-Z][a-zA-Z0-9-]*$").unwrap());

pub(super) const DUMMY_USER: &str = "a";

pub(super) const DUMMY_DN: &str = "uid=a,dc=min,dc=io";

pub(super) const CONNECT_SUGGESTION: &str = "Check:\n    (1) server address\n    (2) TLS parameters,\n    (3) LDAP server's TLS certificate is trusted by s3.lite (when using TLS - highly recommended)\n    (4) SRV Record lookup if given, and\n    (5) LDAP service is up and reachable";

pub(super) const LOOKUP_CONNECT_SUGGESTION: &str = "Check:\n    (1) server address\n    (2) TLS parameters, and\n    (3) LDAP server's TLS certificate is trusted by s3.lite (when using TLS - highly recommended)";

pub(super) const LOOKUP_BIND_SUGGESTION: &str = "Check LDAP Lookup Bind user credentials and if user is allowed to login";
