//! Integration tests of s3lite-etcd: public contract only (`s3lite_etcd::{pkg::etcd, internal::config::{etcd, dns},
//! cmd}`). The client logic runs over an in-memory etcd (`gateway.rs`, a `KvBackend`); `real_etcd.rs` runs the gRPC
//! backend against a real etcd when `S3LITE_TEST_ETCD` names one.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch

mod client;
mod cmd_etcd;
mod common;
mod config_etcd;
mod dns_coredns;
mod dns_operator;
mod dns_path;
mod gateway;
mod panics;
mod real_etcd;
