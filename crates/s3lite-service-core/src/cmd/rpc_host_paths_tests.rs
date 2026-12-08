use super::*;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::sync::atomic::Ordering;

struct UnavailableTransport;

#[async_trait::async_trait]
impl RoundTripper for UnavailableTransport {
    async fn round_trip_streaming(&self, _: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        Err(anyhow!("internode network is unavailable"))
    }
}

#[test]
fn rpc_clients_see_transport_and_token_changes_after_host_creation() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = rpc_host_of(app);
    assert!(host.internode_transport().is_none());
    assert!(host.grid().is_none());
    assert!(host.lock_grid().is_none());
    assert!(!host.is_tls() && !host.is_dist_erasure());
    let token = host.cached_auth_token();
    assert!(token().is_empty());

    let transport: Arc<dyn RoundTripper> = Arc::new(UnavailableTransport);
    *app.infra.internode_transport.write() = Some(transport.clone());
    *app.iam.node_auth_token.write() = "rotated-token".into();
    *app.cells.rt.srv_port.write() = "9443".into();
    app.cells.rt.is_tls.store(true, Ordering::SeqCst);
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    app.cells.rt.set_meta_prefix(upstream()).unwrap();
    assert!(Arc::ptr_eq(&host.internode_transport().unwrap(), &transport));
    assert_eq!(token(), "rotated-token");
    assert_eq!(host.srv_port(), "9443");
    assert!(host.is_tls() && host.is_dist_erasure());
    assert_eq!(host.meta_prefix(), upstream());
    assert_eq!(
        host.drive_max_timeout(),
        app.host_ports().drive_config.snapshot().get_max_timeout()
    );
}

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> MetaPrefix {
    MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}
