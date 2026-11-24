//! Integration tests of s3lite-etcd: public contract only (`crate::{pkg::etcd, internal::config::{etcd, dns},
//! cmd}`). The client logic runs over an in-memory etcd (`gateway.rs`, a `KvBackend`); `grpc_backend.rs` runs the gRPC
//! backend against an in-process gRPC etcd (`fake_etcd.rs`), and `real_etcd.rs` against a real one when `S3LITE_TEST_ETCD`
//! names it.

pub(crate) mod client;
pub(crate) mod cmd_etcd;
pub(crate) mod common;
pub(crate) mod config_etcd;
pub(crate) mod dns_coredns;
pub(crate) mod dns_operator;
pub(crate) mod dns_path;
pub(crate) mod fake_etcd;
pub(crate) mod gateway;
pub(crate) mod grpc_backend;
pub(crate) mod panics;
pub(crate) mod real_etcd;
