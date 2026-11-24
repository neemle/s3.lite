use super::{CertKeyCache, ClientCertResolver};
use rustls::crypto::aws_lc_rs;
use std::sync::Arc;

#[test]
fn the_client_certificate_resolver_has_a_short_debug_form() {
    let resolver = ClientCertResolver { get: Arc::new(|| Err(anyhow::anyhow!("none"))), provider: Arc::new(aws_lc_rs::default_provider()), keys: CertKeyCache::default() };
    assert_eq!(format!("{resolver:?}"), "clientCertResolver");
}
