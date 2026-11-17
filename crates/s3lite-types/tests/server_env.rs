//! Contract of the server-environment hook (`cmd::server_env`) through the public API: the pre-start defaults and the
//! install-once rule, and the endpoint helpers that take their server facts as an explicit `EndpointCtx`. One test body
//! for the hook: the environment is a process-wide `OnceCell`, so the order of the phases must not depend on the test
//! scheduler.
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_s3client::pkg::set::CreateStringSet;
use s3lite_types::cmd::server_env::{serverEnv, ServerEnv, SetServerEnv};
use s3lite_types::cmd::{updateDomainIPs, EndpointCtx, EndpointServerPools, PoolEndpoints};
use std::sync::Mutex;

struct FixedEnv;

impl ServerEnv for FixedEnv {
    fn version_unix(&self) -> u64 {
        1_700_000_000
    }
    fn object_max_versions(&self) -> i64 {
        3
    }
}

static FIXED: FixedEnv = FixedEnv;

fn pre_start_defaults() {
    let pre = serverEnv();
    assert_eq!(pre.version_unix(), 0);
    assert_eq!(pre.object_max_versions(), i64::MAX);
    assert!(pre.decrypt_object_meta(&Default::default(), &[], "k", vec![1]).is_err(), "no decrypter before install");
}

fn install_once() {
    assert!(SetServerEnv(&FIXED));
    assert!(!SetServerEnv(&FIXED), "the first install wins");
    let env = serverEnv();
    assert_eq!((env.version_unix(), env.object_max_versions()), (1_700_000_000, 3));
}

#[test]
fn pre_start_defaults_then_install_once() {
    // Phases in order: the environment is a process-wide OnceCell.
    pre_start_defaults();
    install_once();
}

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
