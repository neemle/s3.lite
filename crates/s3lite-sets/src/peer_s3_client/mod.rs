//! Facade over s3lite-rpc-client plus the cluster-level fan-out that still needs the erasure helpers
//! (`reduceWriteQuorumErrs`, `bucketOpIgnoredErrs`, `isAllBucketsNotFound`) and the local bucket operations:
//! `localPeerS3Client` (this node's side of `peerS3Client`), `S3PeerSys` and `newPeerS3Clients`.

#![warn(unused_must_use)]

mod local_peer_s3_client;
mod s3_peer_sys;
mod s3_peer;
mod pool_errors;

pub use local_peer_s3_client::LocalPeerS3Client;
pub use s3_peer_sys::S3PeerSys;
pub use s3_peer::{new_peer_s3_clients, new_s3_peer_sys};
pub use s3lite_rpc_client::cmd::peer_s3_client::*;

