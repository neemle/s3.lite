//! Items lowered out of `cmd/config_current/part_02_validate_sub_sys_config` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;
use std::sync::Arc;
use std::time::Duration;

// globalRootCertStore converts globalRootCAs (DER list) into a rustls root store.
pub fn global_root_cert_store(runtime: HostPorts<'_>) -> Option<Arc<rustls::RootCertStore>> {
    let cas = runtime.tls.root_cas().clone()?;
    let mut store = rustls::RootCertStore::empty();
    let ders: Vec<rustls::pki_types::CertificateDer<'static>> = cas.iter().map(|der| rustls::pki_types::CertificateDer::from(der.clone())).collect();
    store.add_parsable_certificates(ders);
    Some(Arc::new(store))
}

// globalRootCADers is globalRootCAs: the DER certificates of the trusted roots (what the etcd client verifies against).
pub fn global_root_ca_ders(runtime: HostPorts<'_>) -> Option<Vec<Vec<u8>>> {
    runtime.tls.root_cas().clone().map(|cas| cas.iter().cloned().collect())
}

// cfgHTTPClient is the HTTP client (Go: NewHTTPTransport()) handed to config lookups.
pub fn cfg_http_client(runtime: HostPorts<'_>) -> Option<reqwest::Client> {
    let mut builder = reqwest::Client::builder().connect_timeout(Duration::from_secs(5)).pool_idle_timeout(Duration::from_secs(60));
    if let Some(cas) = runtime.tls.root_cas().as_ref() {
        let mut parsed_roots = rustls::RootCertStore::empty();
        for der in cas.iter() {
            // Reqwest's Rustls backend retains the DER bytes until it builds
            // the client. Reject an unreadable root before adding it.
            if parsed_roots.add(rustls::pki_types::CertificateDer::from(der.as_slice())).is_ok() {
                builder = reqwest::Certificate::from_der(der)
                    .into_iter()
                    .fold(builder, reqwest::ClientBuilder::add_root_certificate);
            }
        }
    }
    builder.build().ok()
}

// drainRespFn is xhttp.DrainBody: dropping the response closes its body.
pub fn drain_resp_fn() -> Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>> {
    Some(Arc::new(|_resp: reqwest::Response| {}))
}

#[cfg(test)]
#[path = "cfg_http_client_tests.rs"]
mod cfg_http_client_tests;

#[cfg(test)]
#[path = "remote_config_trust_tests.rs"]
mod remote_config_trust_tests;
