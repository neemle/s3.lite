//! Integration tests of s3lite-rpc-proto: public contract only (`s3lite_rpc_proto::cmd`), golden wire values.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod common;
mod lock_errors;
mod peer_consts;
mod scanner_corrupt;
mod scanner_wire;
mod storage_consts;
