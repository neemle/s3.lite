use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;

// ---------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------

/// Result - type for high-level names for the validation status of the config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResultKind(pub &'static str);

impl Default for ResultKind {
    fn default() -> ResultKind {
        ResultKind("")
    }
}
