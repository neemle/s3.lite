//! pkg shim `etcd` (owner: G5)
//!
//! `crate::pkg::etcd::clientv3` is the module assumed by `internal::config::{etcd, dns}` for
//! go.etcd.io/etcd/client/v3: a thin, context-less adapter over the typed stand-in in `crate::vendor::etcd`
//! (which has no real etcd backend yet -- every operation that needs a server returns an error).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::etcd as v;

pub mod clientv3 {
    use super::*;

    pub use crate::vendor::etcd::namespace;
    pub use crate::vendor::etcd::{
        mvccpb, DeleteResponse, Event, EventType, GetResponse, IntoOps, LeaseGrantResponse, LeaseID, LeaseKeepAliveResponse, LeaseRevokeResponse,
        OpOption, PutResponse, WatchChan, WatchResponse, KV, Lease, Watcher,
    };
    pub use crate::vendor::etcd::{
        WithCountOnly, WithFromKey, WithKeysOnly, WithLease, WithLimit, WithPrefix, WithPrevKV, WithProgressNotify, WithRange, WithRev, WithSort,
    };
    pub use crate::vendor::etcd::{EventTypeDelete, EventTypePut, NoLease};

    /// Config - clientv3.Config (the subset used by the server).
    #[derive(Clone, Default)]
    pub struct Config {
        // Endpoints is a list of URLs.
        pub Endpoints: Vec<String>,
        // AutoSyncInterval is the interval to update endpoints with its latest members.
        pub AutoSyncInterval: Duration,
        // DialTimeout is the timeout for failing to establish a connection.
        pub DialTimeout: Duration,
        // DialKeepAliveTime is the time after which client pings the server to see if transport is alive.
        pub DialKeepAliveTime: Duration,
        // DialKeepAliveTimeout is the time that the client waits for a response for the keep-alive probe.
        pub DialKeepAliveTimeout: Duration,
        pub MaxCallSendMsgSize: i64,
        pub MaxCallRecvMsgSize: i64,
        // TLS holds the client secure credentials, if any.
        pub TLS: Option<Arc<rustls::ClientConfig>>,
        // Username is a user name for authentication.
        pub Username: String,
        // Password is a password for authentication.
        pub Password: String,
        pub RejectOldCluster: bool,
        pub PermitWithoutStream: bool,
    }

    impl From<Config> for v::Config {
        fn from(c: Config) -> v::Config {
            v::Config {
                Endpoints: c.Endpoints,
                AutoSyncInterval: c.AutoSyncInterval,
                DialTimeout: c.DialTimeout,
                DialKeepAliveTime: c.DialKeepAliveTime,
                DialKeepAliveTimeout: c.DialKeepAliveTimeout,
                MaxCallSendMsgSize: c.MaxCallSendMsgSize,
                MaxCallRecvMsgSize: c.MaxCallRecvMsgSize,
                Username: c.Username,
                Password: c.Password,
                RejectOldCluster: c.RejectOldCluster,
                PermitWithoutStream: c.PermitWithoutStream,
                TLS: v::TlsConfig(c.TLS),
            }
        }
    }

    /// Client - provides and manages an etcd v3 client session.
    #[derive(Clone, Debug, Default)]
    pub struct Client {
        pub KV: v::KV,
        pub Lease: v::Lease,
        pub Watcher: v::Watcher,
        inner: v::Client,
    }

    /// New - creates a new etcd client from a given configuration.
    pub async fn New(cfg: Config) -> Result<Client> {
        let inner = v::New(cfg.into()).await?;
        Ok(Client { KV: inner.KV.clone(), Lease: inner.Lease.clone(), Watcher: inner.Watcher.clone(), inner })
    }

    impl Client {
        /// into_vendor - the underlying `crate::vendor::etcd::Client` (what `globalEtcdClient` stores).
        ///
        /// The namespaced KV/Lease/Watcher handles of this client (the `path_prefix` of the etcd sub-system) travel
        /// with it: the plain `inner` handles have an empty prefix and would store every key outside the namespace.
        pub fn into_vendor(&self) -> v::Client {
            let mut c = self.inner.clone();
            c.KV = self.KV.clone();
            c.Lease = self.Lease.clone();
            c.Watcher = self.Watcher.clone();
            c
        }

        /// Endpoints - lists the registered endpoints for the client.
        pub fn Endpoints(&self) -> Vec<String> {
            self.inner.Endpoints()
        }

        /// Close - shuts down the client's etcd connections.
        pub fn Close(&self) {
            // TODO(port): close the underlying connection once a real backend exists
        }

        /// Get - retrieves keys.
        pub async fn Get(&self, key: &str, opts: impl IntoOps) -> Result<GetResponse> {
            self.into_vendor().Get(&(), key, opts).await
        }

        /// Put - puts a key-value pair into etcd.
        pub async fn Put(&self, key: &str, val: &str, opts: impl IntoOps) -> Result<PutResponse> {
            self.into_vendor().Put(&(), key, val, opts).await
        }

        /// Delete - deletes a key (or a range/prefix with options).
        pub async fn Delete(&self, key: &str, opts: impl IntoOps) -> Result<DeleteResponse> {
            self.into_vendor().Delete(&(), key, opts).await
        }

        /// Watch - watches on a key or prefix.
        pub fn Watch(&self, key: &str, opts: impl IntoOps) -> WatchChan {
            self.into_vendor().Watch(&(), key, opts)
        }

        /// Grant - creates a new lease.
        pub async fn Grant(&self, ttl: i64) -> Result<LeaseGrantResponse> {
            self.into_vendor().Grant(&(), ttl).await
        }

        /// Revoke - revokes the given lease.
        pub async fn Revoke(&self, id: LeaseID) -> Result<LeaseRevokeResponse> {
            self.into_vendor().Revoke(&(), id).await
        }

        /// KeepAliveOnce - renews the lease once.
        pub async fn KeepAliveOnce(&self, id: LeaseID) -> Result<LeaseKeepAliveResponse> {
            self.into_vendor().KeepAliveOnce(&(), id).await
        }

        /// KeepAlive - keeps the given lease alive forever.
        pub async fn KeepAlive(&self, id: LeaseID) -> Result<tokio::sync::mpsc::Receiver<LeaseKeepAliveResponse>> {
            self.into_vendor().KeepAlive(&(), id).await
        }
    }
}
