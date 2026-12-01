use super::*;
use crate::cmd::AppState;
use crate::pkg::certs;

#[test]
fn an_unreadable_tls_root_does_not_disable_configuration_clients() {
    const ROOT: &[u8] = include_bytes!("../../../../s3lite-testkit/fixtures/tls/ca.crt");
    let app = AppState::new();
    let mut roots = certs::new_cert_pool();
    assert!(roots.append_certs_from_pem(ROOT));

    // A truncated DER certificate can still be carried in a valid PEM block.
    let mut truncated = roots.0[0].clone();
    truncated.truncate(32);
    roots.0.push(truncated);
    *app.cells.rt.root_c_as.write() = Some(Arc::new(roots.0));

    assert_eq!(global_root_cert_store(app.host_ports()).unwrap().len(), 1);
    assert!(cfg_http_client(app.host_ports()).is_some(), "the configuration client must still be available");
}
