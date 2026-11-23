use crate::pkg::net as xnet;
use crate::internal::logger::target::loggertypes as types;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use crossbeam_channel::{Receiver, Sender, bounded};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use crate::internal::{once, store};
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use std::time::Duration;
use std::path::Path;
use crate::internal::logger::target::stored::existing_only;

// anonymous struct `TLS` of Config
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ConfigTLS {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(skip)]
    pub root_c_as: Option<s3lite_tlskit::RootCertStore>,
    #[serde(rename = "skipVerify")]
    pub skip_verify: bool,
    #[serde(rename = "clientAuth")]
    pub client_auth: i32, // tls.ClientAuthType: carried by the config, a client does not use it
    #[serde(rename = "clientTLSCert")]
    pub client_tls_cert: String,
    #[serde(rename = "clientTLSKey")]
    pub client_tls_key: String,
}
