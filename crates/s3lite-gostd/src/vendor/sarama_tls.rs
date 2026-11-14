//! vendor shim `sarama_tls` (owner: G4) -- stand-in for github.com/Shopify/sarama/tools/tls (sarama tls helper).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::crypto_tls as tls;

/// NewConfig returns a new tls.Config; when both a client certificate and key
/// file are given the key pair is loaded and set as the client certificate.
pub fn NewConfig(clientCert: &str, clientKey: &str) -> Result<tls::Config> {
    let mut tlsConfig = tls::Config::default();

    if clientCert != "" && clientKey != "" {
        let cert = tls::LoadX509KeyPair(clientCert, clientKey)?;
        tlsConfig.Certificates = vec![cert];
    }

    Ok(tlsConfig)
}
