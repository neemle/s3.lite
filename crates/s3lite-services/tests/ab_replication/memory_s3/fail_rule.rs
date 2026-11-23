use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::request::Request;

/// A request that fails on purpose: it matches by method, a part of the path and a query key.
#[derive(Debug, Clone)]
pub struct FailRule {
    pub method: String,
    pub path_contains: String,
    /// A query key the request has, and the value it must have when given.
    pub query: Option<(String, Option<String>)>,
    pub status: u16,
    pub code: String,
    /// How many matching requests fail; `None` for all of them.
    pub times: Option<usize>,
}

impl FailRule {
pub fn new(method: &str, path_contains: &str, status: u16, code: &str) -> FailRule {
        FailRule { method: method.to_string(), path_contains: path_contains.to_string(), query: None, status, code: code.to_string(), times: None }
    }

pub fn with_query(mut self, key: &str) -> FailRule {
        self.query = Some((key.to_string(), None));
        self
    }

pub fn with_query_value(mut self, key: &str, value: &str) -> FailRule {
        self.query = Some((key.to_string(), Some(value.to_string())));
        self
    }

pub fn times(mut self, times: usize) -> FailRule {
        self.times = Some(times);
        self
    }

pub(super) fn matches(&self, request: &Request) -> bool {
        request.method == self.method && request.path.contains(&self.path_contains) && self.query.as_ref().is_none_or(|(key, wanted)| match wanted {
                Some(wanted) => request.query_value(key) == Some(wanted.as_str()),
                None => request.has_query(key),
            })
    }
}
