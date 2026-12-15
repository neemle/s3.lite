//! Integration tests of s3lite-etcd: public contract only (`s3lite_etcd::{pkg::etcd, internal::config::{etcd, dns},
//! cmd}`). The client logic runs over an in-memory etcd (`gateway.rs`, a `KvBackend`); `grpc_backend.rs` runs the gRPC
//! backend against an in-process gRPC etcd (`fake_etcd.rs`), and `real_etcd.rs` against a real one when `S3LITE_TEST_ETCD`
//! names it.

mod client;
mod cmd_etcd;
mod common;
mod config_etcd;
mod dns_coredns;
mod dns_hosts;
mod dns_operator;
mod dns_path;
mod fake_etcd;
mod gateway;
mod grpc_backend;
mod panics;
mod real_etcd;
