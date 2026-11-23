use http_body_util::BodyExt as _;
use crate::internal::http::dial_dnscache::{Conn, LookupHost, dial_context_with_lookup_host, net_join_host_port};
use crate::internal::http::dial_linux::{DialContext, new_internode_dial_context};
use crate::internal::http::listener::TCPOptions;
use crate::internal::http::tlsconf::new_client_config;
use crate::internal::http::tlsverify::{go_dial_error, go_tls_connect_error};
use s3lite_tlskit::config::TlsConfig;
use anyhow::{anyhow, bail};
use bytes::Bytes;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;
use futures::FutureExt;
use s3lite_kernel::domain::kernel::roundtrip::{
    DEFAULT_TRANSPORT, HttpRequest, HttpResponse, ReqBody, RoundTripper, async_reader_body,
    body_reader, collect_response, empty_body, full_body, round_trip_ctx,
};
use hyper_util::client::legacy::connect::{Connected, Connection};
use crate::internal::http::transports::x509_cert_pool::X509CertPool;
use crate::internal::http::transports::transport::Transport;
use crate::internal::http::transports::constants::{READ_BUFFER_SIZE, TLS_CLIENT_SESSION_CACHE_SIZE, WRITE_BUFFER_SIZE};

// ConnSettings - contains connection settings.
#[derive(Clone, Default)]
pub struct ConnSettings {
    pub dial_context: Option<DialContext>, // Custom dialContext, DialTimeout is ignored if this is already setup.
    pub lookup_host: Option<LookupHost>,   // Custom lookupHost, is nil on containerized deployments.
    pub dial_timeout: Duration,

    // TLS Settings
    pub root_c_as: Option<X509CertPool>,
    pub cipher_suites: Vec<u16>,

    // HTTP2
    pub enable_http2: bool,

    // TCP Options
    pub tcp_options: TCPOptions,
}

impl ConnSettings {
pub fn get_default_transport(&self, mut max_idle_conns_per_host: i32) -> Transport {
        if max_idle_conns_per_host <= 0 {
            max_idle_conns_per_host = 1024;
        }

        let dial_context = self.dial_context.clone().unwrap_or_else(|| {
            dial_context_with_lookup_host(self.lookup_host.clone(), Some(new_internode_dial_context(self.dial_timeout, self.tcp_options.clone())))
        });

        let tls_client_config = TlsConfig {
            root_c_as: self.root_c_as.clone(),
            cipher_suites: self.cipher_suites.clone(),
            client_session_cache: TLS_CLIENT_SESSION_CACHE_SIZE,
            insecure_skip_verify: false,
            get_client_certificate: None,
        };

        // For more details about various values used here refer
        // https://golang.org/pkg/net/http/#Transport documentation
        let tr = Transport {
            proxy_from_environment: true,
            dial_context: Some(dial_context),
            max_idle_conns_per_host,
            write_buffer_size: WRITE_BUFFER_SIZE,
            read_buffer_size: READ_BUFFER_SIZE,
            idle_conn_timeout: Duration::from_secs(15),
            response_header_timeout: Duration::from_secs(15 * 60), // Conservative timeout is the default (for s3.lite internode)
            tls_handshake_timeout: Duration::from_secs(10),
            tls_client_config: Some(Box::new(tls_client_config)),
            force_attempt_http2: self.enable_http2,
            // Go net/http automatically unzip if content-type is
            // gzip disable this feature, as we are always interested
            // in raw stream.
            disable_compression: true,
            ..Default::default()
        };

        // https://github.com/golang/go/issues/23559
        // https://github.com/golang/go/issues/42534
        // https://github.com/golang/go/issues/43989
        // https://github.com/golang/go/issues/33425
        // https://github.com/golang/go/issues/29246
        // if tlsConfig != nil {
        // 	trhttp2, _ := http2.ConfigureTransports(tr)
        // 	if trhttp2 != nil {
        // 		// ReadIdleTimeout is the timeout after which a health check using ping
        // 		// frame will be carried out if no frame is received on the
        // 		// connection. 5 minutes is sufficient time for any idle connection.
        // 		trhttp2.ReadIdleTimeout = 5 * time.Minute
        // 		// PingTimeout is the timeout after which the connection will be closed
        // 		// if a response to Ping is not received.
        // 		trhttp2.PingTimeout = dialTimeout
        // 		// DisableCompression, if true, prevents the Transport from
        // 		// requesting compression with an "Accept-Encoding: gzip"
        // 		trhttp2.DisableCompression = true
        // 	}
        // }

        tr
    }

// NewInternodeHTTPTransport returns transport for internode s3.lite connections.
    pub fn new_internode_http_transport(&self, max_idle_conns_per_host: i32) -> Box<dyn Fn() -> Arc<dyn RoundTripper> + Send + Sync> {
        let mut tr = self.get_default_transport(max_idle_conns_per_host);

        // Settings specific to internode requests.
        tr.tls_handshake_timeout = Duration::from_secs(15);

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone() as Arc<dyn RoundTripper>)
    }

// NewCustomHTTPProxyTransport is used only for proxied requests, specifically
    // only supports HTTP/1.1
    pub fn new_http_transport_with_timeout(&self, timeout: Duration) -> Transport {
        let mut tr = self.get_default_transport(0);

        // Settings specific to this transport.
        tr.response_header_timeout = timeout;
        tr
    }

// NewHTTPTransportWithClientCerts returns a new http configuration used for
    // communicating with client cert authentication.
    pub async fn new_http_transport_with_client_certs(&self, ctx: CancellationToken, client_cert: &str, client_key: &str) -> Result<Transport> {
        let mut transport = self.new_http_transport_with_timeout(Duration::from_secs(60));
        if client_cert != "" && client_key != "" {
            // tls.LoadX509KeyPair is config::LoadX509KeyPair here (it yields the TlsCertificate the manager serves).
            let cert_manager = crate::pkg::certs::new_manager(&Ctx::from(&ctx), client_cert, client_key, crate::internal::config::load_x509_key_pair)?;
            cert_manager.update_reload_duration(Duration::from_secs(10));
            cert_manager.reload_on_signal(crate::pkg::certs::SIGHUP); // allow reloads upon SIGHUP
            transport.tls_client_config.as_mut().unwrap().get_client_certificate = Some(Arc::new(move || cert_manager.get_client_certificate()));
        }
        Ok(transport)
    }

// NewRemoteTargetHTTPTransport returns a new http configuration
    // used while communicating with the remote replication targets.
    pub fn new_remote_target_http_transport(&self, insecure: bool) -> Box<dyn Fn() -> Arc<Transport> + Send + Sync> {
        let mut tr = self.get_default_transport(0);

        tr.tls_handshake_timeout = Duration::from_secs(10);
        tr.response_header_timeout = Duration::ZERO;
        tr.tls_client_config.as_mut().unwrap().insecure_skip_verify = insecure;

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone())
    }
}
