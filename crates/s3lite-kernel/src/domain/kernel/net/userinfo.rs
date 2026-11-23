use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::port_host::escape_user;

// ------------------------------------------------------------------------------------------------
// URL (Go net/url.URL)
// ------------------------------------------------------------------------------------------------

/// Userinfo - username and optional password.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Userinfo {
    pub username: String,
    pub password: Option<String>,
}

impl Userinfo {
pub fn username(&self) -> String {
        self.username.clone()
    }

pub fn password(&self) -> (String, bool) {
        self.password
            .as_ref()
            .map_or_else(|| (String::new(), false), |password| (password.clone(), true))
    }

pub fn string(&self) -> String {
        let mut encoded = escape_user(&self.username);
        if let Some(password) = &self.password {
            encoded.push(':');
            encoded.push_str(&escape_user(password));
        }
        encoded
    }
}
