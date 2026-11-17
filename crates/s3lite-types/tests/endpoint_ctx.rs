//! The endpoint helpers that take their server facts as an explicit `EndpointCtx`.
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_s3client::pkg::set::CreateStringSet;
use s3lite_types::cmd::{updateDomainIPs, EndpointCtx, EndpointServerPools, PoolEndpoints};
use std::sync::Mutex;

#[test]
fn the_default_endpoint_context_is_the_pre_start_server() {
    let ctx = EndpointCtx::default();
    assert_eq!((ctx.srvPort.as_str(), ctx.srvHost.as_str(), ctx.isTLS, ctx.orchestrated), ("9000", "", false, false));
    assert!(!(ctx.osSignalPending)());
    (ctx.setDomainIPs)(StringSet::default());
}

#[test]
fn pool_index_is_found_by_command_line() {
    let mut pools = EndpointServerPools::default();
    assert_eq!(pools.GetPoolIdx("http://a/d{1...4}"), -1);
    pools.0.push(PoolEndpoints { CmdLine: "http://a/d{1...4}".to_string(), ..Default::default() });
    pools.0.push(PoolEndpoints { CmdLine: "http://b/d{1...4}".to_string(), ..Default::default() });
    assert_eq!(pools.GetPoolIdx("http://b/d{1...4}"), 1);
    assert_eq!(pools.GetPoolIdx("http://c/d{1...4}"), -1);
}

#[test]
fn domain_ips_go_to_the_sink_of_the_context() {
    let got = Mutex::new(Vec::new());
    let sink = |ips: StringSet| *got.lock().unwrap() = ips.ToSlice();
    let ctx = EndpointCtx { srvPort: "9100".to_string(), setDomainIPs: &sink, ..EndpointCtx::default() };
    let ips = ["10.1.2.3:9000", "127.0.0.1:9000", "[::1]:9000", "192.168.0.9"].map(String::from).to_vec();
    updateDomainIPs(CreateStringSet(ips), &ctx);
    assert_eq!(
        *got.lock().unwrap(),
        vec!["10.1.2.3:9000".to_string(), "192.168.0.9:9100".to_string()],
        "loopback addresses are dropped; a bare host gets the server port"
    );
}
