use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;

// ---- Rust-side request accessors (Go's *http.Request fields) ----
// TODO(port): the server layer must insert RemoteAddr / TlsInfo into request extensions.
#[derive(Clone, Debug, Default)]
pub struct RemoteAddr(pub String);
