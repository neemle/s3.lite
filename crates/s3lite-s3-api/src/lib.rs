//! The S3 surface, served by the `s3s` crate over the object layer.
//!
//! `s3s` owns what the S3 protocol is: operation routing, SigV4/SigV2/presigned/POST-policy/aws-chunked verification,
//! request parsing into typed inputs, the XML (de)serialisation of outputs and the error documents. This crate keeps
//! only what is ours: the credential lookup and the IAM / bucket policy decision (`access`), the mapping of our API
//! error table onto `S3Error` (`errors`), the object-layer calls (`put`, `get`, `list`, `multipart`, `bucket`) and the
//! hyper-level front service (`front`) that mounts the s3s service on the listener: it answers every request that no
//! surface (admin, STS, internode, health, metrics) claimed, so the whole S3 path space is s3s's.
#![recursion_limit = "512"]
mod access;
mod acl_obj;
mod access_table;
mod attrs;
mod audit;
mod bucket;
mod cfg_common;
mod cfg_cors;
mod cfg_digest;
mod cfg_encryption;
mod cfg_lifecycle;
mod cfg_lock;
mod cfg_notification;
mod cfg_policy;
mod cfg_replication;
mod call;
mod bucket_dummy;
mod bucket_list;
mod bucket_tagging;
mod bucket_versioning;
mod chain;
mod convert;
mod copy;
mod copy_meta;
mod copy_part;
mod copy_part_pipe;
mod copy_pipe;
mod copy_range;
mod copy_reply;
mod copy_src;
mod copy_state;
mod cors;
mod ctx;
mod delete;
mod delete_multi;
mod delete_multi_reply;
mod delete_multi_run;
mod delete_scope;
#[cfg(test)]
mod doubles_tests;
mod envelope;
mod errdoc;
mod errors;
mod frames;
mod forward;
mod front;
mod get;
mod guard;
mod head;
mod legal_hold;
mod list;
mod list_common;
mod list_v1;
mod list_versions;
mod multipart;
mod multipart_list;
mod part;
mod post;
mod post_fields;
mod precond;
mod put;
mod put_enc;
mod put_lock;
mod put_pre;
mod put_reply;
mod raw_body;
mod read;
mod reply;
mod restore;
mod retention;
mod s3;
mod s3conf;
mod select;
mod tagging;
mod tagging_get;
mod stack;
mod sure;
mod stats;
mod throttle;
mod trace;
mod track;
mod write;

// The in-process server suite remains available to ordinary test runs.
#[cfg(all(test, not(coverage)))]
mod tests;

use s3lite_http::internal::http::FrontService;
use s3lite_services::cmd::AppState;

use std::sync::Arc;

pub use front::request_service;
pub use stack::Stack as RequestService;

/// The front service that answers every request no surface claimed with `s3s` (install it with `Server::UseFrontService`); the state is the
/// one of the server it is installed in.
pub fn front(state: &'static AppState) -> Arc<dyn FrontService> {
    Arc::new(front::S3Front::new(state))
}
