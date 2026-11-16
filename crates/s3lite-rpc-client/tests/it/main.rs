//! Integration tests of s3lite-rpc-client: public contract only (`s3lite_rpc_client::cmd`, `RpcClientEnv`), against an
//! in-process fake peer / storage server on 127.0.0.1 ephemeral ports (REST) and in-process grid managers (grid), no
//! root crate. The host the clients are given is created once by `common::env()`.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod common;
mod errors;
mod grid_lock;
mod grid_peer;
mod grid_peer_s3;
mod grid_storage;
mod offline_online;
mod panics;
mod rest_peer;
mod rest_storage;
