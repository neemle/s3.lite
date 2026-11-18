//! The endpoint helpers that take their server facts as an explicit `EndpointCtx`.
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_s3client::pkg::set::create_string_set;
use s3lite_types::cmd::{update_domain_i_ps, EndpointCtx, EndpointServerPools, PoolEndpoints};
use std::sync::Mutex;

#[test]
fn the_default_endpoint_context_is_the_pre_start_server() {
    let ctx = EndpointCtx::default();
    assert_eq!((ctx.srv_port.as_str(), ctx.srv_host.as_str(), ctx.is_tls, ctx.orchestrated), ("9000", "", false, false));
    assert!(!(ctx.os_signal_pending)());
    (ctx.set_domain_i_ps)(StringSet::default());
}

#[test]
fn pool_index_is_found_by_command_line() {
    let mut pools = EndpointServerPools::default();
    assert_eq!(pools.get_pool_idx("http://a/d{1...4}"), -1);
    pools.0.push(PoolEndpoints { cmd_line: "http://a/d{1...4}".to_string(), ..Default::default() });
    pools.0.push(PoolEndpoints { cmd_line: "http://b/d{1...4}".to_string(), ..Default::default() });
    assert_eq!(pools.get_pool_idx("http://b/d{1...4}"), 1);
    assert_eq!(pools.get_pool_idx("http://c/d{1...4}"), -1);
}

#[test]
fn domain_ips_go_to_the_sink_of_the_context() {
    let got = Mutex::new(Vec::new());
    let sink = |ips: StringSet| *got.lock().unwrap() = ips.to_slice();
    let ctx = EndpointCtx { srv_port: "9100".to_string(), set_domain_i_ps: &sink, ..EndpointCtx::default() };
    let ips = ["10.1.2.3:9000", "127.0.0.1:9000", "[::1]:9000", "192.168.0.9"].map(String::from).to_vec();
    update_domain_i_ps(create_string_set(ips), &ctx);
    assert_eq!(
        *got.lock().unwrap(),
        vec!["10.1.2.3:9000".to_string(), "192.168.0.9:9100".to_string()],
        "loopback addresses are dropped; a bare host gets the server port"
    );
}
