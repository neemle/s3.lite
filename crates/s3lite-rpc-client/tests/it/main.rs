//! Integration tests of s3lite-rpc-client: public contract only (`s3lite_rpc_client::cmd`, `RpcClientEnv`), against an
//! in-process fake peer / storage server on 127.0.0.1 ephemeral ports (REST) and in-process grid managers (grid), no
//! root crate. The host the clients are given is created once by `common::env()`.
mod common;
mod errors;
mod gob_wire;
mod grid_lock;
mod grid_peer;
mod grid_peer_s3;
mod grid_storage;
mod mrf_cancel;
mod offline_online;
mod panics;
mod peer_calls;
mod peer_construct;
mod peer_s3_calls;
mod rest_peer;
mod restore_gate;
mod rest_storage;
mod small_calls;
mod storage_calls;
