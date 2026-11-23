use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;

// ---------------------------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------------------------

/// TlsConfig - TLS settings for the LDAP connection (subset of crypto/tls.Config).
#[derive(Clone, Debug, Default)]
pub struct TlsConfig {
    pub server_name: String,
    pub min_version: u16,
    pub next_protos: Vec<String>,
    pub client_session_cache: i32,
    pub cipher_suites: Vec<u16>,
    pub root_c_as: Option<Arc<rustls::RootCertStore>>,
    pub insecure_skip_verify: bool,
}

impl TlsConfig {
/// ToRustls - builds the rustls client configuration.
    // TODO(port): CipherSuites / MinVersion / session cache / ALPN are not mapped; InsecureSkipVerify is passed
    // to the dialer as `DialOpt::InsecureSkipVerify` instead of being handled here.
    pub fn to_rustls(&self) -> Arc<rustls::ClientConfig> {
        let roots: rustls::RootCertStore = self.root_c_as.as_ref().map_or_else(rustls::RootCertStore::empty, |roots| (**roots).clone());
        goldap::tls_config_with_roots(roots)
    }
}
