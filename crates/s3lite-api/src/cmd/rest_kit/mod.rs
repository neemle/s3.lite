//! Building blocks of the axum surfaces that are not the S3 protocol (internode, health, metrics; admin, STS and KMS
//! follow): the request view, error replies, keep-alive replies, the trace layer and the path guard.
//!
//! Nothing here knows the S3 protocol or the net/http-style shims; a surface is an `axum::Router` that the server
//! mounts next to the S3 handler (`crate::internal::http::Surface`).
#![warn(unused_must_use)]

pub mod admin;
pub(crate) mod admin_auth;
pub(crate) mod admin_proxy;
pub(crate) mod admin_stream;
pub(crate) mod admin_sts;
pub(crate) mod admin_reply;
pub(crate) mod admin_iam;
pub(crate) mod admin_zipbuf;
pub mod guard;
pub mod keepalive;
pub mod reply;
pub mod req;
pub mod routes;
pub mod trace;

pub use admin::{AdminCall, AdminErr, AdminResult, native, native_checked};
pub use admin_sts::{StsOut, is_form_content_type, sts_form_values, sts_native};
pub use admin_stream::{Frame, StreamKind, StreamOut, chunk_frames, json_line, ok_json_line, pump, stream_reply};
pub use admin_iam::parent_or_self;
pub use admin_zipbuf::ZipBuf;
pub use guard::bad_path_layer;
pub use keepalive::{KeepAlive, keepalive_response, receiver_body};
pub use reply::{PeerErr, StorageErr, bytes_reply, empty_reply, gob_bytes, gob_reply, json_error, set_header, status_reply};
pub use req::RestReq;
pub use trace::{OpName, TraceCfg, named, trace_layer};
