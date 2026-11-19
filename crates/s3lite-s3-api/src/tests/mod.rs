//! Tests of the S3 surface: a whole single-node server (real object layer over temporary drives, IAM, bucket metadata) lives in
//! the test process and every request goes through the s3s service with a real signature (`gateway`, `request`).
//! Each area has a file of its own.
mod gateway;
mod request;
mod signer;

mod access;
mod bucket_config;
mod batch;
mod buckets;
mod compression;
mod depth;
mod encryption;
mod guard;
mod listing;
mod locks;
mod multipart;
mod object_config;
mod objects;
mod protocol;
mod replica;
mod resilience;
mod sweep;

pub(crate) use gateway::{gateway, run, Gateway, Setup};
pub(crate) use request::{Reply, Req};
