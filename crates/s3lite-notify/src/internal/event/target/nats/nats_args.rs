use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(feature = "nats")]
use s3lite_notify_adapters::nats::nats_block;
use crate::internal::event::target::nats::NATSArgsJetStream;

#[cfg(all(test, feature = "nats"))]
#[path = "nats_tls_tests.rs"]
mod tls_tests;

#[cfg(all(test, feature = "nats"))]
#[path = "nats_seed_tests.rs"]
mod seed_tests;

#[cfg(all(test, feature = "nats"))]
#[path = "nats_pair_tests.rs"]
mod pair_tests;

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

    #[cfg(feature = "nats")]
    pub(super) fn connect_options(&self) -> Result<async_nats::ConnectOptions> {
        self.connect_options_with_tls(Self::connect_without_server_verification)
    }

    #[cfg(feature = "nats")]
    fn connect_options_with_tls(
        &self,
        insecure_tls: impl FnOnce(&Self, async_nats::ConnectOptions) -> Result<async_nats::ConnectOptions>,
    ) -> Result<async_nats::ConnectOptions> {
        let mut conn_opts = self.base_connect_options();
        if let Some((username, password)) = self.event_login() {
            conn_opts = conn_opts.user_and_password(username, password);
        }
        if self.user_credentials != "" {
            conn_opts = nats_block(conn_opts.credentials_file(&self.user_credentials))?;
        }
        if self.token != "" {
            conn_opts = conn_opts.token(self.token.clone());
        }
        if self.n_key_seed != "" {
            conn_opts = conn_opts.nkey(self.nkey_seed()?);
        }
        let require_tls = self.secure || self.tls || self.tls_handshake_first;
        if require_tls {
            conn_opts = conn_opts.require_tls(true);
        }
        if self.tls_handshake_first {
            conn_opts = conn_opts.tls_first();
        }
        if require_tls && self.tls_skip_verify {
            return insecure_tls(self, conn_opts);
        }
        if self.cert_authority != "" {
            conn_opts = conn_opts.add_root_certificates(std::path::PathBuf::from(&self.cert_authority));
        }
        if self.client_cert != "" && self.client_key != "" {
            conn_opts = conn_opts.add_client_certificate(std::path::PathBuf::from(&self.client_cert), std::path::PathBuf::from(&self.client_key));
        }
        Ok(conn_opts)
    }

    // The login of the event connection: only a complete pair is used, half a pair is left out of the CONNECT frame.
    fn event_login(&self) -> Option<(String, String)> {
        (self.username != "" && self.password != "").then(|| (self.username.clone(), self.password.clone()))
    }

    #[cfg(feature = "nats")]
    fn nkey_seed(&self) -> Result<String> {
        use anyhow::Context;

        let inline = self.n_key_seed.trim();
        if nkeys::KeyPair::from_seed(inline).is_ok() {
            return Ok(inline.to_string());
        }

        let contents = std::fs::read_to_string(&self.n_key_seed).context("unable to read NATS NKey seed file")?;
        let seed = contents.trim();
        nkeys::KeyPair::from_seed(seed).map_err(|_| anyhow!("invalid NATS NKey seed file"))?;
        Ok(seed.to_string())
    }

    #[cfg(feature = "nats")]
    fn connect_without_server_verification(&self, options: async_nats::ConnectOptions) -> Result<async_nats::ConnectOptions> {
        self.insecure_tls_settings()
            .and_then(|settings| s3lite_http::internal::http::new_client_config(&settings, false))
            .map(|mut config| {
                config.alpn_protocols.clear();
                options.tls_client_config(config)
            })
    }

    // The TLS settings of a connection that does not verify the server: the client certificate pair, when one is configured,
    // is still offered to it.
    #[cfg(feature = "nats")]
    fn insecure_tls_settings(&self) -> Result<s3lite_http::internal::http::TlsConfig> {
        use s3lite_http::internal::http::{GetClientCertificateFunc, TlsConfig};
        use std::sync::Arc;

        let mut settings = TlsConfig { insecure_skip_verify: true, ..Default::default() };
        if !self.client_cert.is_empty() && !self.client_key.is_empty() {
            let certificate = Arc::new(crate::internal::config::load_x509_key_pair(&self.client_cert, &self.client_key)?);
            let identity: GetClientCertificateFunc = Arc::new(move || Ok(certificate.clone()));
            settings.get_client_certificate = Some(identity);
        }
        Ok(settings)
    }

    #[cfg(feature = "nats")]
    fn base_connect_options(&self) -> async_nats::ConnectOptions {
        let options = async_nats::ConnectOptions::new().name("s3.lite Notification").max_reconnects(None);
        if self.ping_interval > 0 {
            options.ping_interval(std::time::Duration::from_nanos(self.ping_interval as u64))
        } else {
            options
        }
    }
}
