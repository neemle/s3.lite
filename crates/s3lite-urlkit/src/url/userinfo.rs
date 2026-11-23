use crate::escape::{Mode, escape, should_escape, unescape};
use crate::values::{Values, parse_query_partial};
use anyhow::{Result, anyhow};
use std::fmt;

/// Userinfo is the username and the optional password of a URL.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Userinfo {
    pub username: String,
    pub password: Option<String>,
}

impl fmt::Display for Userinfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let username = escape(&self.username, Mode::UserPassword);
        match &self.password {
            Some(password) => write!(f, "{username}:{}", escape(password, Mode::UserPassword)),
            None => f.write_str(&username),
        }
    }
}
