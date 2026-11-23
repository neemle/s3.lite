use s3lite_ports::cmd::*;
use s3lite_services::cmd::{AppState, BucketsState, InfraState};
use crate::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use s3lite_admin_types::PeerSite;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::site_rpc_backend::SiteRpc;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tonic::Status;
use tower::Service;

/// The objects the speed tests of a site write and read: they live in memory, the content is of no interest.
pub(super) type Scratch = Arc<Mutex<HashMap<String, Bytes>>>;
