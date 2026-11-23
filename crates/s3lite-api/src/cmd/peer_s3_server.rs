//! PORT OF go-src/cmd/peer-s3-server.go (309 lines)
#![warn(unused_must_use)]
use base64::Engine as _;

// peerS3Bucket* query keys live in s3lite-rpc-proto (inter-node wire vocabulary shared with the clients).
pub use s3lite_rpc_proto::cmd::peer_s3_common::*;






