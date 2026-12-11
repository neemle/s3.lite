//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct PoolDisksLayout {
    pub cmdline: String,
    pub layout: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct DisksLayout {
    pub legacy: bool,
    pub pools: Vec<PoolDisksLayout>,
}

#[derive(Debug, Clone, Default)]
pub struct ServerCtxt {
    pub json: bool,
    pub quiet: bool,
    pub anonymous: bool,
    pub strict_s3_compat: bool,
    pub addr: String,
    /// The address of the management APIs (admin, KMS) when they have a listener of their own.
    pub admin_addr: String,
    /// The directory of the files of the web console; empty looks for `frontend-classic/dist` and serves it when it holds a console.
    pub console_dir: String,
    pub config_dir: String,
    pub certs_dir: String,
    pub config_dir_set: bool,
    pub certs_dir_set: bool,
    pub interface: String,

    pub root_user: String,
    pub root_pwd: String,

    pub mem_limit: u64,

    pub user_timeout: Duration,
    pub idle_timeout: Duration,
    pub read_header_timeout: Duration,
    pub max_idle_conns_per_host: isize,

    pub send_buf_size: isize,
    pub recv_buf_size: isize,
    pub cross_domain_xml: String,
    // The layout of disks as interpreted
    pub layout: DisksLayout,
}
