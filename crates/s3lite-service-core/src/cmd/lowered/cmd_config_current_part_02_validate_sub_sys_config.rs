//! Items lowered out of `cmd/config_current/part_02_validate_sub_sys_config` so that the crates form a DAG (services split, phase A).

use crate::cmd::RuntimeState;
use std::sync::Arc;
use std::time::Duration;
use crate::internal::config;

// globalRootCertStore converts globalRootCAs (DER list) into a rustls root store.
pub fn global_root_cert_store(runtime: &RuntimeState) -> Option<Arc<rustls::RootCertStore>> {
    let cas = runtime.root_c_as.read().clone()?;
    let mut store = rustls::RootCertStore::empty();
    let ders: Vec<rustls::pki_types::CertificateDer<'static>> = cas.iter().map(|der| rustls::pki_types::CertificateDer::from(der.clone())).collect();
    store.add_parsable_certificates(ders);
    Some(Arc::new(store))
}

// cfgHTTPClient is the HTTP client (Go: NewHTTPTransport()) handed to config lookups.
pub fn cfg_http_client(runtime: &RuntimeState) -> Option<reqwest::Client> {
    let mut builder = reqwest::Client::builder().connect_timeout(Duration::from_secs(5)).pool_idle_timeout(Duration::from_secs(60));
    if let Some(cas) = runtime.root_c_as.read().as_ref() {
        for der in cas.iter() {
            if let Ok(certificate) = reqwest::Certificate::from_der(der) {
                builder = builder.add_root_certificate(certificate);
            }
        }
    }
    builder.build().ok()
}

// drainRespFn is xhttp.DrainBody: dropping the response closes its body.
pub fn drain_resp_fn() -> Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>> {
    Some(Arc::new(|_resp: reqwest::Response| {}))
}
