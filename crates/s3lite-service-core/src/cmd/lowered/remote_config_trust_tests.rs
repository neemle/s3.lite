use super::*;
use crate::cmd::AppState;
use crate::pkg::certs;

const ROOT: &[u8] = include_bytes!("../../../../s3lite-testkit/fixtures/tls/ca.crt");

#[test]
fn configuration_clients_see_the_node_trust_roots() {
    let app = AppState::new();
    let host = app.host_ports();
    assert!(global_root_ca_ders(host).is_none());
    assert!(global_root_cert_store(host).is_none());
    assert!(cfg_http_client(host).is_some());

    let mut roots = certs::new_cert_pool();
    assert!(roots.append_certs_from_pem(ROOT));
    let trusted = roots.0;
    *app.cells.rt.root_c_as.write() = Some(Arc::new(trusted.clone()));
    assert_eq!(crate::cmd::conn_settings_of(host).root_c_as.unwrap().len(), 1);
    assert_eq!(global_root_ca_ders(host).unwrap(), trusted);
    assert_eq!(global_root_cert_store(host).unwrap().len(), 1);
    assert!(cfg_http_client(host).is_some());
}

#[test]
fn disposing_of_a_configuration_response_releases_its_body() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let body_released = Arc::new(AtomicBool::new(false));
    let guard = scopeguard::guard(body_released.clone(), |flag| flag.store(true, Ordering::SeqCst));
    let body = futures::stream::unfold(guard, |guard| async move {
        Some((Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"configuration")), guard))
    });
    let response = reqwest::Response::from(::http::Response::new(reqwest::Body::wrap_stream(body)));
    assert!(!body_released.load(Ordering::SeqCst));
    drain_resp_fn().unwrap()(response);
    assert!(body_released.load(Ordering::SeqCst));
}
