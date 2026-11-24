//! Integration tests of s3lite-rpc-client: public contract only (`crate::cmd`, `RpcClientEnv`), against an
//! in-process fake peer / storage server on 127.0.0.1 ephemeral ports (REST) and in-process grid managers (grid), no
//! root crate. The host the clients are given is created once by `common::env()`.
pub(crate) mod common;
pub(crate) mod errors;
pub(crate) mod gob_wire;
pub(crate) mod grid_lock;
pub(crate) mod grid_peer;
pub(crate) mod grid_peer_s3;
pub(crate) mod grid_storage;
pub(crate) mod offline_online;
pub(crate) mod panics;
pub(crate) mod peer_calls;
pub(crate) mod peer_construct;
pub(crate) mod peer_s3_calls;
pub(crate) mod rest_peer;
pub(crate) mod restore_gate;
pub(crate) mod rest_storage;
pub(crate) mod small_calls;
pub(crate) mod storage_calls;
