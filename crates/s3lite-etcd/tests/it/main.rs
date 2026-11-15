//! Integration tests of s3lite-etcd: public contract only (`s3lite_etcd::{pkg::etcd, internal::config::{etcd, dns},
//! cmd}`). The etcd transport is the real gateway client of `s3lite-gostd`; the server side is an in-process fake of
//! the etcd v3 gRPC gateway (`gateway.rs`), so every assertion is about bytes that crossed a socket.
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
