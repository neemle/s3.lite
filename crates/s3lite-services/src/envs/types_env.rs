//! Installs the server environment of `s3lite-types` (`s3lite_types::cmd::server_env`): the endpoint, xl.meta and storage
//! stems of that crate read the process-wide state of the root through the `ServerEnv` hook, because statics do not move
//! into a library crate. Called once from `init_all`; the implementation is stateless and reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use s3lite_types::cmd::server_env::{ServerEnv, SetServerEnv};
use std::sync::atomic::Ordering;

struct RootServerEnv;

impl ServerEnv for RootServerEnv {
    fn srv_port(&self) -> String {
        globalSrvPort.read().clone()
    }

    fn srv_host(&self) -> String {
        globalSrvHost.read().clone()
    }

    fn is_tls(&self) -> bool {
        globalIsTLS.load(Ordering::SeqCst)
    }

    fn os_signal_pending(&self) -> bool {
        app().life.os_signal_ch.1.try_lock().map(|mut g| g.try_recv().is_ok()).unwrap_or(false)
    }

    fn version_unix(&self) -> u64 {
        globalVersionUnix.load(Ordering::SeqCst)
    }

    fn object_max_versions(&self) -> i64 {
        globalAPIConfig.getObjectMaxVersions()
    }

    fn orchestrated(&self) -> bool {
        *orchestrated
    }

    fn pool_cmd_lines(&self) -> Vec<String> {
        globalEndpoints.read().iter().map(|ep| ep.CmdLine.clone()).collect()
    }

    fn set_domain_ips(&self, ips: crate::domain::kernel::set::StringSet) {
        *globalDomainIPs.write() = ips;
    }

    fn decrypt_object_meta(&self, oi: &ObjectInfo, base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        decryptObjectMetaNoHeader(oi, base_key, input)
    }

    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        crate::internal::grid::GetByteBufferCap(cap)
    }

    fn put_byte_buffer(&self, b: Vec<u8>) {
        crate::internal::grid::PutByteBuffer(b)
    }
}

static ROOT_SERVER_ENV: RootServerEnv = RootServerEnv;

/// Hands the root's process-wide state to `s3lite-types`; false when an environment was installed before.
pub fn install_server_env() -> bool {
    SetServerEnv(&ROOT_SERVER_ENV)
}
