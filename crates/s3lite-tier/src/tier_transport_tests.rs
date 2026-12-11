use crate::{AppState, new_warm_backend, new_warm_backend_s3, new_warm_backend_srv};
use anyhow::Result;
use async_trait::async_trait;
use http::{HeaderMap, HeaderValue, Method, Request, Response, Uri, header};
use s3lite_admin_types as admin;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, body_reader, full_body};
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound};
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;

mod tier_transport_s3;
mod tier_transport_remote_upload;
use tier_transport_s3::{attach, config, remote_config, reply};
