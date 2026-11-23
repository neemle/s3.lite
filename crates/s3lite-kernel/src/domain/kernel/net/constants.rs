use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;

pub(super) static HOST_LABEL_REGEXP: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?$").unwrap());

pub(super) const FALLBACK_NETWORK_DOWN_ERRORS: &[&str] = &[
    "connection closed by foreign host",
    "connection reset by peer",
    "broken pipe",
    "no such host",
    "network is unreachable",
    "host is unreachable",
    "no route to host",
    "dns error",
    "failed to lookup address",
    "name or service not known",
    "temporary failure in name resolution",
    "server misbehaving",
    "connection refused",
    "use of closed network connection",
];
