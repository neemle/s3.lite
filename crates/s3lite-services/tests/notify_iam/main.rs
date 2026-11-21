//! The notification system of a node against its peers (a real grid on loopback and HTTP servers for the REST calls), and the
//! parts of IAM that reach the peers, the directory (LDAP) and the storage (etcd): what is asked of every peer, what is
//! aggregated from their answers, which failures are reported, and the IAM state after the calls.
#![recursion_limit = "512"]
mod cluster;
mod common;
mod iam_directory;
mod iam_groups;
mod iam_ldap_queries;
mod iam_openid;
mod iam_peers;
mod notify_fan_out;
mod notify_queries;
mod notify_streams;
#[allow(dead_code, reason = "the memory etcd of the IAM tests: only part of it is used here")]
#[path = "../iam_locks_listing/memory_etcd.rs"]
mod memory_etcd;
#[allow(dead_code, reason = "the server of the IAM tests: only part of it is used here")]
#[path = "../iam_locks_listing/server.rs"]
mod server;
