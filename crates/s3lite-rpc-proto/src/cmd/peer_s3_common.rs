//! Query keys of the peer S3 (bucket) grid calls (Go `peer-s3-server.go`), shared by the server and `s3lite-rpc-client`.
#![warn(unused_must_use)]

pub const PEER_S3_BUCKET: &str = "bucket";
pub const PEER_S3_BUCKET_DELETED: &str = "bucket-deleted";
pub const PEER_S3_BUCKET_DRY_RUN: &str = "dry-run";
pub const PEER_S3_BUCKET_FORCE_CREATE: &str = "force-create";
pub const PEER_S3_BUCKET_FORCE_DELETE: &str = "force-delete";
