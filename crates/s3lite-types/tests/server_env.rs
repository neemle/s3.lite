//! Contract of the server-environment hook (`cmd::server_env`) through the public API: the pre-start defaults, the
//! install-once rule, and the endpoint helpers that read the environment. One test body: the environment is a process-wide
//! `OnceCell`, so the order of the phases matters and must not depend on the test scheduler.
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_s3client::pkg::set::CreateStringSet;
use s3lite_types::cmd::server_env::{serverEnv, ServerEnv, SetServerEnv};
use s3lite_types::cmd::{updateDomainIPs, EndpointServerPools};
use std::sync::Mutex;

struct FixedEnv {
    domain_ips: Mutex<Vec<String>>,
}

impl ServerEnv for FixedEnv {
    fn srv_port(&self) -> String {
        "9100".to_string()
    }
    fn srv_host(&self) -> String {
        "node-1".to_string()
    }
    fn is_tls(&self) -> bool {
        true
    }
    fn version_unix(&self) -> u64 {
        1_700_000_000
    }
    fn object_max_versions(&self) -> i64 {
        3
    }
    fn orchestrated(&self) -> bool {
        true
    }
    fn pool_cmd_lines(&self) -> Vec<String> {
        vec!["http://a/d{1...4}".to_string(), "http://b/d{1...4}".to_string()]
    }
    fn set_domain_ips(&self, ips: StringSet) {
        *self.domain_ips.lock().unwrap() = ips.ToSlice();
    }
    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        Vec::with_capacity(cap.max(64))
    }
}

static FIXED: FixedEnv = FixedEnv { domain_ips: Mutex::new(Vec::new()) };

fn pre_start_defaults() {
    let pre = serverEnv();
    assert_eq!(pre.srv_port(), "9000");
    assert_eq!(pre.srv_host(), "");
    assert!(!pre.is_tls() && !pre.os_signal_pending() && !pre.orchestrated());
    assert_eq!(pre.version_unix(), 0);
    assert_eq!(pre.object_max_versions(), i64::MAX);
    assert!(pre.pool_cmd_lines().is_empty());
    assert_eq!(EndpointServerPools::default().GetPoolIdx("http://a/d{1...4}"), -1);
    let buf = pre.get_byte_buffer(10);
    assert!(buf.is_empty() && buf.capacity() >= 10);
    pre.put_byte_buffer(buf);
    assert!(pre.decrypt_object_meta(&Default::default(), "k", vec![1]).is_err(), "no decrypter before install");
}

fn install_once() {
    assert!(SetServerEnv(&FIXED));
    assert!(!SetServerEnv(&FIXED), "the first install wins");
    let env = serverEnv();
    assert_eq!((env.srv_port().as_str(), env.srv_host().as_str(), env.is_tls()), ("9100", "node-1", true));
    assert_eq!((env.version_unix(), env.object_max_versions(), env.orchestrated()), (1_700_000_000, 3, true));
    assert!(env.get_byte_buffer(10).capacity() >= 64);
}

fn endpoint_helpers_read_the_environment() {
    let pools = EndpointServerPools::default();
    assert_eq!(pools.GetPoolIdx("http://b/d{1...4}"), 1);
    assert_eq!(pools.GetPoolIdx("http://c/d{1...4}"), -1);
    let ips = ["10.1.2.3:9000", "127.0.0.1:9000", "[::1]:9000", "192.168.0.9"].map(String::from).to_vec();
    updateDomainIPs(CreateStringSet(ips));
    assert_eq!(
        *FIXED.domain_ips.lock().unwrap(),
        vec!["10.1.2.3:9000".to_string(), "192.168.0.9:9100".to_string()],
        "loopback addresses are dropped; a bare host gets the server port"
    );
}

#[test]
fn pre_start_defaults_then_install_once() {
    // Phases in order: the environment is a process-wide OnceCell.
    pre_start_defaults();
    install_once();
    endpoint_helpers_read_the_environment();
}
