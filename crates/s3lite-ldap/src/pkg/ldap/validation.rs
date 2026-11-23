use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;
use crate::pkg::ldap::constants::CONFIG_OK;
use crate::pkg::ldap::result_kind::ResultKind;

/// Validation returns feedback on the configuration. The `Suggestion` field needs to be "printed" for friendly
/// display (it can contain escaped newlines `\n`).
#[derive(Clone, Debug, Default)]
pub struct Validation {
    pub result: ResultKind,
    pub detail: String,
    pub suggestion: String,
    pub err_cause: Option<String>,
}

impl Validation {
pub(super) fn of(result: ResultKind, detail: impl Into<String>, suggestion: impl Into<String>) -> Validation {
        Validation { result: result, detail: detail.into(), suggestion: suggestion.into(), err_cause: None }
    }

/// Error instance for Validation.
    pub fn error(&self) -> String {
        if self.result == CONFIG_OK {
            return String::new();
        }
        format!("{}: {}", self.result.0, self.detail)
    }

/// FormatError returns detailed validation error information.
    pub fn format_error(&self) -> String {
        if self.result == CONFIG_OK {
            return String::new();
        }
        let mut messages = vec![format!("Result: {}", self.result.0), format!("Detail: {}", self.detail)];
        if self.suggestion != "" {
            messages.push(format!("Suggestion: {}", self.suggestion));
        }
        if let Some(cause) = &self.err_cause {
            messages.push(format!("Due to: {}", cause));
        }
        messages.join("\n")
    }

/// IsOk - returns if the validation succeeded.
    pub fn is_ok(&self) -> bool {
        self.result == CONFIG_OK
    }
}

impl fmt::Display for Validation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for Validation {}
