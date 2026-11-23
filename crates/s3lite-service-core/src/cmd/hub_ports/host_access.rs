//! The access ports of `s3lite-host-ports` implemented over the owner cells: the KMS slot, the TLS material, the directories of
//! the configuration, the listener options and the etcd client of the configuration store live in the cells.
#![warn(unused_must_use)]
use crate::cmd::config_dir;
use crate::cmd::hub_ports::bucket_targets::RemoteTargetAdministration;
use crate::cmd::hub_ports::event_notifier::NotificationRules;
use s3lite_bucket_types::bucket_meta_ports::BucketMetadataStore;
use s3lite_host_ports::access::{ConfigDirectories, ConfigStoreAccess, ServerOptions, StorageTuning, TlsMaterial};
use s3lite_host_ports::config_dir::ConfigDir;
use s3lite_types::reloc::layout::ServerCtxt;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::http as xhttp;
use crate::pkg::certs;
use std::sync::Arc;

impl StorageTuning for RuntimeState {
    fn version_unix(&self) -> u64 {
        self.version_unix.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn fso_sync(&self) -> bool {
        self.fso_sync.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn root_disk_threshold(&self) -> u64 {
        self.root_disk_threshold.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl TlsMaterial for RuntimeState {
    fn root_cas(&self) -> Option<Arc<Vec<Vec<u8>>>> {
        self.root_c_as.as_ref()
    }
    fn public_certs(&self) -> Vec<Vec<u8>> {
        self.public_certs.read().clone()
    }
    fn certs_manager(&self) -> Option<Arc<certs::Manager>> {
        self.tls_certs.as_ref()
    }
}

impl ConfigDirectories for RuntimeState {
    fn config_dir(&self) -> Arc<ConfigDir> {
        self.config_dir.read().clone()
    }
    fn certs_dir(&self) -> Arc<ConfigDir> {
        self.certs_dir.read().clone()
    }
    fn certs_ca_dir(&self) -> Arc<ConfigDir> {
        self.certs_ca_dir.read().clone()
    }
}

impl ServerOptions for RuntimeState {
    fn server_ctxt(&self) -> ServerCtxt {
        self.server_ctxt.read().clone()
    }
    fn tcp_options(&self) -> xhttp::TCPOptions {
        self.tcp_options.read().clone()
    }
    fn domain_ips(&self) -> crate::pkg::set::StringSet {
        self.domain_i_ps.read().clone()
    }
    fn srv_client(&self) -> Option<Arc<crate::s3_client::Client>> {
        self.srv_client.as_ref()
    }
    fn endpoint_errors(&self) -> &parking_lot::Mutex<std::collections::HashMap<String, std::collections::HashMap<String, i64>>> {
        &self.print_endpoint_error_state
    }
}

impl ConfigStoreAccess for ConfigState {
    fn etcd_client(&self) -> Option<Arc<s3lite_etcd::EtcdClient>> {
        self.etcd_client.as_ref()
    }
    fn server_config_lock(&self) -> &parking_lot::RwLock<()> {
        &self.server_config_mu
    }
    fn bucket_federation(&self) -> bool {
        self.bucket_federation.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn auto_encryption(&self) -> bool {
        self.auto_encryption.load(std::sync::atomic::Ordering::SeqCst)
    }
}
