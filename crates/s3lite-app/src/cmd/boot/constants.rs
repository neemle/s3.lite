use crate::cmd::*;
use s3lite_api::prelude::*;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::http as xhttp;
use s3lite_api::s3_client as s3c;
use s3lite_api::internal::{auth, color, config, logger};
use s3lite_api::internal::config::api;
use s3lite_api::pkg::{certs, env};
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::sync::atomic::Ordering;

/// What the operator is told when the first-start bootstrap is invalid or fails.
pub(super) const FIRST_START_MESSAGE: &str = "Invalid first-start bootstrap configuration";

/// The directory the web console is looked for in when no directory is given.
pub(super) const DEFAULT_CONSOLE_DIR: &str = "frontend/dist";
