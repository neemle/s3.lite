use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::deliver_stored;
use std::time::Duration;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_servers::nats_block;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_conn::NatsConn;
use crate::internal::event::target::nats::nats_args_jet_stream::NATSArgsJetStream;

// NATSArgs - NATS target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NATSArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "address")]
    pub address: xnet::Host,
    #[serde(rename = "subject")]
    pub subject: String,
    #[serde(rename = "username")]
    pub username: String,
    #[serde(rename = "userCredentials")]
    pub user_credentials: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "token")]
    pub token: String,
    #[serde(rename = "nKeySeed")]
    pub n_key_seed: String,
    #[serde(rename = "tls")]
    pub tls: bool,
    #[serde(rename = "tlsSkipVerify")]
    pub tls_skip_verify: bool,
    #[serde(rename = "tlsHandshakeFirst")]
    pub tls_handshake_first: bool,
    #[serde(rename = "secure")]
    pub secure: bool,
    #[serde(rename = "certAuthority")]
    pub cert_authority: String,
    #[serde(rename = "clientCert")]
    pub client_cert: String,
    #[serde(rename = "clientKey")]
    pub client_key: String,
    #[serde(rename = "pingInterval")]
    pub ping_interval: i64,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(rename = "jetStream")]
    pub jet_stream: NATSArgsJetStream,

    #[serde(skip)] // json:"-"
    pub root_c_as: Option<Vec<u8>>, // *x509.CertPool (PEM)
}

impl NATSArgs {
// Validate NATSArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }

        if self.address.is_blank() {
            return Err(anyhow!("empty address"));
        }

        if self.subject == "" {
            return Err(anyhow!("empty subject"));
        }

        if self.client_cert != "" && self.client_key == "" || self.client_cert == "" && self.client_key != "" {
            return Err(anyhow!("cert and key must be specified as a pair"));
        }

        if self.username != "" && self.password == "" || self.username == "" && self.password != "" {
            return Err(anyhow!("username and password must be specified as a pair"));
        }

        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }

// To obtain a nats connection from args.
#[cfg(feature = "nats")]
    pub(crate) fn connect_nats(&self) -> Result<NatsConn> {
        let mut conn_opts = async_nats::ConnectOptions::new().name("s3.lite Notification").max_reconnects(None);
        if self.username != "" && self.password != "" {
            conn_opts = conn_opts.user_and_password(self.username.clone(), self.password.clone());
        }
        if self.user_credentials != "" {
            conn_opts = nats_block(conn_opts.credentials_file(&self.user_credentials))?;
        }
        if self.token != "" {
            conn_opts = conn_opts.token(self.token.clone());
        }
        if self.n_key_seed != "" {
            conn_opts = conn_opts.nkey(self.n_key_seed.clone());
        }
        if self.secure || self.tls && self.tls_skip_verify {
            // nats.Secure(nil)
            // TODO(port): TLSSkipVerify has no async-nats equivalent
            conn_opts = conn_opts.require_tls(true);
        } else if self.tls {
            // nats.Secure(&tls.Config{RootCAs: n.RootCAs})
            // TODO(port): RootCAs (in-memory pool) -> add_root_certificates(path)
            conn_opts = conn_opts.require_tls(true);
        }
        if self.tls_handshake_first {
            conn_opts = conn_opts.tls_first();
        }
        if self.cert_authority != "" {
            conn_opts = conn_opts.add_root_certificates(std::path::PathBuf::from(&self.cert_authority));
        }
        if self.client_cert != "" && self.client_key != "" {
            conn_opts = conn_opts.add_client_certificate(std::path::PathBuf::from(&self.client_cert), std::path::PathBuf::from(&self.client_key));
        }
        Ok(nats_block(conn_opts.connect(self.address.string()))?)
    }
}
