use crate::pkg::net as xnet;
use s3lite_kafka as sk;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::existing_only;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};

// anonymous struct in Go: TLS struct {...} `json:"tls"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct KafkaArgsTLS {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(skip)] // json:"-"
    pub root_c_as: Option<Vec<u8>>, // *x509.CertPool (PEM)
    #[serde(rename = "skipVerify")]
    pub skip_verify: bool,
    #[serde(rename = "clientAuth")]
    pub client_auth: i32, // tls.ClientAuthType
    #[serde(rename = "clientTLSCert")]
    pub client_tls_cert: String,
    #[serde(rename = "clientTLSKey")]
    pub client_tls_key: String,
}
