//! An in-process etcd that speaks gRPC (the server types of `etcd-client`, feature `build-server`): the KV, Lease, Watch and
//! Maintenance services over a map, and a lock service written against the `v3lockpb` wire format. It is what the gRPC
//! backend of the client talks to in the tests.
//!
//! Not verified against a real etcd: authentication (the Auth service types are not exported by the client crate), TLS client
//! certificate checks, transactions, compaction, lease expiry by time and the ordering guarantees of a cluster. The tests
//! of `real_etcd.rs` cover those when `S3LITE_TEST_ETCD` names a cluster.

mod constants;
mod cluster;
mod fake_etcd;
mod shared;
mod services;
mod free_lock;
mod lock_request;
mod lock_response;
mod lock_server;
mod lock_method;

pub use fake_etcd::FakeEtcd;

