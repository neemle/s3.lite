//! Query keys of the peer S3 (bucket) grid calls (Go `peer-s3-server.go`), shared by the server and `s3lite-rpc-client`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub const peerS3Bucket: &str = "bucket";
pub const peerS3BucketDeleted: &str = "bucket-deleted";
pub const peerS3BucketDryRun: &str = "dry-run";
pub const peerS3BucketForceCreate: &str = "force-create";
pub const peerS3BucketForceDelete: &str = "force-delete";
