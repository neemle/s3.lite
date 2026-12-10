//! Tests of the S3 surface: a whole single-node server (real object layer over temporary drives, IAM, bucket metadata) lives in
//! the test process and every request goes through the s3s service with a real signature (`gateway`, `request`).
//! Each area has a file of its own.
mod faulty;
mod faults;
mod federation;
mod forwarding;
mod gateway;
mod request;
mod selects;
mod signer;

mod access;
pub mod audit;
mod bucket_config;
mod batch;
mod buckets;
mod compression;
mod config_bad;
mod copies;
mod cors_matrix;
mod depth;
mod edges;
mod encryption;
mod guard;
mod listing;
mod locks;
mod multipart;
mod network;
mod object_config;
mod objects;
mod post_form;
mod post_policy_nesting;
mod protocol;
mod reads;
mod remote;
mod replica;
mod replication;
mod resilience;
mod sweep;
mod tiering;
mod writes;

pub(crate) use faulty::FaultyObjects;
pub(crate) use gateway::{gateway, run, Gateway, Setup};
pub(crate) use request::{Reply, Req};
