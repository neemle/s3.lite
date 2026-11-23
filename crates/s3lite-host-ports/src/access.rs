//! Narrow ports over the owner cells for what is neither a node fact nor a settings snapshot (DOS-106): the KMS the encryption
//! seals with, the TLS material, the directories of the configuration, the listener options and the etcd client of the
//! configuration store. At most five methods per trait; the cells implement them, consumers hold them in [`HostPorts`].
#![warn(unused_must_use)]
use crate::config_dir::ConfigDir;
use s3lite_crypto::internal::kms;
use s3lite_http::internal::http as xhttp;
use s3lite_http::pkg::certs;
use s3lite_state::Svc;
use s3lite_types::reloc::layout::ServerCtxt;
use std::sync::Arc;

/// The KMS the object encryption and the bucket metadata encryption seal keys with.
pub trait KmsAccess: Send + Sync {
    /// The KMS, `None` until the boot code installs one.
    fn kms(&self) -> Option<Arc<kms::KMS>>;
}

impl KmsAccess for Svc<kms::KMS> {
    fn kms(&self) -> Option<Arc<kms::KMS>> {
        self.as_ref()
    }
}

/// The certificates the server presents and trusts.
pub trait TlsMaterial: Send + Sync {
    /// The CA root certificates (DER); `None` means the system pool is used.
    fn root_cas(&self) -> Option<Arc<Vec<Vec<u8>>>>;
    /// The public certificates of the server (DER).
    fn public_certs(&self) -> Vec<Vec<u8>>;
    /// The certificate manager of the listener, when TLS is on.
    fn certs_manager(&self) -> Option<Arc<certs::Manager>>;
}

/// The directories the configuration and the certificates live in.
pub trait ConfigDirectories: Send + Sync {
    fn config_dir(&self) -> Arc<ConfigDir>;
    fn certs_dir(&self) -> Arc<ConfigDir>;
    fn certs_ca_dir(&self) -> Arc<ConfigDir>;
}

/// The options of the listener and the command line the server was started with.
pub trait ServerOptions: Send + Sync {
    fn server_ctxt(&self) -> ServerCtxt;
    fn tcp_options(&self) -> xhttp::TCPOptions;
    /// The IP addresses of the domains the node serves (bucket DNS).
    fn domain_ips(&self) -> s3lite_kernel::domain::kernel::set::StringSet;
    /// The client of the server itself (speed tests, health probes), `None` until the boot code installs it.
    fn srv_client(&self) -> Option<Arc<s3lite_s3client::Client>>;
    /// The endpoint errors that were already printed (printed once per endpoint and kind).
    fn endpoint_errors(&self) -> &parking_lot::Mutex<std::collections::HashMap<String, std::collections::HashMap<String, i64>>>;
}

/// The etcd client the configuration and the bucket DNS store live in.
pub trait ConfigStoreAccess: Send + Sync {
    /// The client, `None` while no etcd is configured.
    fn etcd_client(&self) -> Option<Arc<s3lite_etcd::EtcdClient>>;
    /// Held for reading while a consumer reads the server configuration that the applier rewrites under the write side.
    fn server_config_lock(&self) -> &parking_lot::RwLock<()>;
    /// Bucket federation was requested (the DNS store answers for the buckets of other tenants).
    fn bucket_federation(&self) -> bool;
    /// Auto-encryption turns every request that is not SSE-C into an SSE-S3 request.
    fn auto_encryption(&self) -> bool;
}

/// What the drives of this node are told about the build and the machine.
pub trait StorageTuning: Send + Sync {
    /// The unix timestamp of the version of the binary.
    fn version_unix(&self) -> u64;
    /// Writes to the drives are O_SYNC.
    fn fso_sync(&self) -> bool;
    /// The root disk threshold of the drive checks (0 when not set).
    fn root_disk_threshold(&self) -> u64;
}
