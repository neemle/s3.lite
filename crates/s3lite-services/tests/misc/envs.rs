//! What the endpoint stems of the lower crates read from the node: the listen address, the TLS flag, a pending signal and the
//! sink of the resolved domain IPs.
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_iam::IamStoreSlots;
use s3lite_ports::hubs::iam::tls;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{AppState, GLOBAL_SRV_DEFAULT_PORT, host};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::envs::types_env::with_endpoint_ctx;
use std::sync::atomic::Ordering;

fn node() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_context_carries_the_listen_address_and_the_tls_flag_of_the_node() {
    let app = node();
    let (port, host, tls) = with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| (ctx.srv_port.clone(), ctx.srv_host.clone(), ctx.is_tls));
    assert_eq!((port.as_str(), host.as_str(), tls), (GLOBAL_SRV_DEFAULT_PORT, "", false));
    *app.cells.rt.srv_port.write() = "9100".to_string();
    *app.cells.rt.srv_host.write() = "10.0.0.7".to_string();
    app.cells.rt.is_tls.store(true, Ordering::SeqCst);
    let (port, host, tls) = with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| (ctx.srv_port.clone(), ctx.srv_host.clone(), ctx.is_tls));
    assert_eq!((port.as_str(), host.as_str(), tls), ("9100", "10.0.0.7", true));
}

#[test]
fn a_pending_signal_is_seen_once() {
    let app = node();
    assert!(!with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| (ctx.os_signal_pending)()));
    app.life.os_signal_ch.0.try_send(15).expect("the signal channel has room");
    let seen = with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| ((ctx.os_signal_pending)(), (ctx.os_signal_pending)()));
    assert_eq!(seen, (true, false), "the signal is consumed by the first look");
}

#[test]
fn the_resolved_domain_ips_are_stored_on_the_node() {
    let app = node();
    let ips = StringSet::from(vec!["10.0.0.1".to_string(), "10.0.0.2".to_string()]);
    with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| (ctx.set_domain_i_ps)(ips.clone()));
    assert_eq!(*app.cells.rt.domain_i_ps.read(), ips);
}
