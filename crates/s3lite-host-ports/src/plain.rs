//! Port implementations that are plain data: nothing in them reads the process; the server uses the thread-local generator
//! and the system clock, the bed of a test uses the fixed values.
#![warn(unused_must_use)]
use crate::access::{ConfigDirectories, ConfigStoreAccess, ServerOptions, StorageTuning, TlsMaterial};
use crate::config_dir::ConfigDir;
use s3lite_http::internal::http as xhttp;
use s3lite_http::pkg::certs;
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_ports::hubs::runtime::Rng;
use s3lite_types::reloc::layout::ServerCtxt;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Random numbers from the generator of the calling thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreadRng;

thread_local! {
    static NEXT_U64: Cell<fn() -> u64> = const { Cell::new(rand::random::<u64>) };
}

impl Rng for ThreadRng {
    fn next_u64(&self) -> u64 {
        NEXT_U64.try_with(Cell::get).unwrap_or(rand::random::<u64>)()
    }
}

#[cfg(test)]
mod strict_unit_tests;

/// TLS material that is fixed (none unless the test sets some).
#[derive(Default)]
pub struct FixedTlsMaterial {
    pub root_cas: Option<Arc<Vec<Vec<u8>>>>,
    pub public_certs: Vec<Vec<u8>>,
}

impl TlsMaterial for FixedTlsMaterial {
    fn root_cas(&self) -> Option<Arc<Vec<Vec<u8>>>> {
        self.root_cas.clone()
    }
    fn public_certs(&self) -> Vec<Vec<u8>> {
        self.public_certs.clone()
    }
    fn certs_manager(&self) -> Option<Arc<certs::Manager>> {
        None
    }
}

/// Directories that are fixed values.
#[derive(Default)]
pub struct FixedConfigDirectories {
    pub config_dir: Arc<ConfigDir>,
    pub certs_dir: Arc<ConfigDir>,
    pub certs_ca_dir: Arc<ConfigDir>,
}

impl ConfigDirectories for FixedConfigDirectories {
    fn config_dir(&self) -> Arc<ConfigDir> {
        self.config_dir.clone()
    }
    fn certs_dir(&self) -> Arc<ConfigDir> {
        self.certs_dir.clone()
    }
    fn certs_ca_dir(&self) -> Arc<ConfigDir> {
        self.certs_ca_dir.clone()
    }
}

/// Listener options that are fixed values.
#[derive(Default)]
pub struct FixedServerOptions {
    pub server_ctxt: ServerCtxt,
    pub tcp_options: xhttp::TCPOptions,
    pub domain_ips: StringSet,
    pub endpoint_errors: parking_lot::Mutex<HashMap<String, HashMap<String, i64>>>,
}

impl ServerOptions for FixedServerOptions {
    fn server_ctxt(&self) -> ServerCtxt {
        self.server_ctxt.clone()
    }
    fn tcp_options(&self) -> xhttp::TCPOptions {
        self.tcp_options.clone()
    }
    fn domain_ips(&self) -> StringSet {
        self.domain_ips.clone()
    }
    fn srv_client(&self) -> Option<Arc<s3lite_s3client::Client>> {
        None
    }
    fn endpoint_errors(&self) -> &parking_lot::Mutex<HashMap<String, HashMap<String, i64>>> {
        &self.endpoint_errors
    }
}

/// A configuration store without etcd.
#[derive(Default)]
pub struct FixedConfigStore {
    pub server_config_mu: parking_lot::RwLock<()>,
    pub bucket_federation: AtomicBool,
    pub auto_encryption: AtomicBool,
}

impl ConfigStoreAccess for FixedConfigStore {
    fn etcd_client(&self) -> Option<Arc<s3lite_etcd::EtcdClient>> {
        None
    }
    fn server_config_lock(&self) -> &parking_lot::RwLock<()> {
        &self.server_config_mu
    }
    fn bucket_federation(&self) -> bool {
        self.bucket_federation.load(Ordering::SeqCst)
    }
    fn auto_encryption(&self) -> bool {
        self.auto_encryption.load(Ordering::SeqCst)
    }
}

/// Drive tuning that is fixed.
#[derive(Default)]
pub struct FixedStorageTuning {
    pub version_unix: AtomicU64,
    pub fso_sync: AtomicBool,
    pub root_disk_threshold: AtomicU64,
}

impl StorageTuning for FixedStorageTuning {
    fn version_unix(&self) -> u64 {
        self.version_unix.load(Ordering::SeqCst)
    }
    fn fso_sync(&self) -> bool {
        self.fso_sync.load(Ordering::SeqCst)
    }
    fn root_disk_threshold(&self) -> u64 {
        self.root_disk_threshold.load(Ordering::SeqCst)
    }
}
