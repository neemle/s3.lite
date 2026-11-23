//! PORT OF go-src/internal/config/etcd/etcd.go (182 lines)
#![warn(unused_must_use)]
use crate::prelude::Result;
use std::time::Duration;
use base64::Engine as _;
use crate::internal::config;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::client::{EtcdClient, EtcdConfig, EtcdTls};

// Default values used while communicating with etcd.
pub const DEFAULT_DIAL_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_DIAL_KEEP_ALIVE: Duration = Duration::from_secs(30);

// etcd environment values
pub(crate) const ENDPOINTS: &str = "endpoints";
pub(crate) const PATH_PREFIX: &str = "path_prefix";
pub(crate) const CORE_DNS_PATH: &str = "coredns_path";
pub(crate) const CLIENT_CERT: &str = "client_cert";
pub(crate) const CLIENT_CERT_KEY: &str = "client_cert_key";

pub const ENV_ETCD_ENDPOINTS: &str = "S3LITE_ETCD_ENDPOINTS";
pub const ENV_ETCD_PATH_PREFIX: &str = "S3LITE_ETCD_PATH_PREFIX";
pub const ENV_ETCD_CORE_DNS_PATH: &str = "S3LITE_ETCD_COREDNS_PATH";
pub const ENV_ETCD_CLIENT_CERT: &str = "S3LITE_ETCD_CLIENT_CERT";
pub const ENV_ETCD_CLIENT_CERT_KEY: &str = "S3LITE_ETCD_CLIENT_CERT_KEY";

// DefaultKVS - default KV settings for etcd.
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: ENDPOINTS.to_string(),
            value: String::new(),
            ..Default::default()
        },
        config::KV {
            key: PATH_PREFIX.to_string(),
            value: String::new(),
            ..Default::default()
        },
        config::KV {
            key: CORE_DNS_PATH.to_string(),
            value: "/skydns".to_string(),
            ..Default::default()
        },
        config::KV {
            key: CLIENT_CERT.to_string(),
            value: String::new(),
            ..Default::default()
        },
        config::KV {
            key: CLIENT_CERT_KEY.to_string(),
            value: String::new(),
            ..Default::default()
        },
    ])
});

// Config - server etcd config.
#[derive(Clone, Default)]
pub struct Config {
    pub enabled: bool,
    pub path_prefix: String,
    pub core_dns_path: String,
    pub config: EtcdConfig,
}

// New - initialize new etcd client: every key it touches lives below the path prefix.
pub async fn new(cfg: Config) -> Result<Option<EtcdClient>> {
    if !cfg.enabled {
        return Ok(None);
    }
    Ok(Some(EtcdClient::connect(&cfg.config, &cfg.path_prefix).await?))
}

pub fn parse_endpoints(endpoints: &str) -> Result<(Vec<String>, bool)> {
    let etcd_endpoints: Vec<String> = endpoints.split(config::VALUE_SEPARATOR).map(std::string::ToString::to_string).collect();

    let mut etcd_secure: bool = false;
    for endpoint in &etcd_endpoints {
        let url = xnet::parse_httpurl(endpoint)?;
        if etcd_secure && url.scheme.as_str() == "http" {
            return Err(config::errorf(&format!("all endpoints should be https or http: {endpoint}")).into());
        }
        // If one of the endpoint is https, we will use https directly.
        etcd_secure = etcd_secure || url.scheme.as_str() == "https";
    }

    Ok((etcd_endpoints, etcd_secure))
}

// Enabled returns if etcd is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    let endpoints = kvs.get_value(ENDPOINTS);
    endpoints != ""
}

// LookupConfig - Initialize new etcd config.
pub fn lookup_config(kvs: &config::KVS, root_c_as: Option<Vec<Vec<u8>>>) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::check_valid_keys(config::ETCD_SUB_SYS, &kvs, &DEFAULT_KVS, &[])?;

    let endpoints = env::get_value(ENV_ETCD_ENDPOINTS, &kvs.get_value(ENDPOINTS));
    if endpoints == "" {
        return Ok(cfg);
    }

    let (etcd_endpoints, etcd_secure) = parse_endpoints(&endpoints)?;

    cfg.enabled = true;
    cfg.config.dial_timeout = DEFAULT_DIAL_TIMEOUT;
    cfg.config.keep_alive_time = DEFAULT_DIAL_KEEP_ALIVE;
    cfg.config.keep_alive_timeout = DEFAULT_DIAL_TIMEOUT;
    // Disable etcd client SDK logging, etcd client
    // incorrectly starts logging in unexpected data
    // format.
    // TODO(port): cfg.LogConfig = &zap.Config{Level: zap.NewAtomicLevelAt(zap.FatalLevel), Encoding: "console"}
    cfg.config.endpoints = etcd_endpoints;
    cfg.core_dns_path = env::get_value(ENV_ETCD_CORE_DNS_PATH, &kvs.get_value(CORE_DNS_PATH));
    // Default path prefix for all keys on etcd, other than CoreDNSPath.
    cfg.path_prefix = env::get_value(ENV_ETCD_PATH_PREFIX, &kvs.get_value(PATH_PREFIX));
    if etcd_secure {
        cfg.config.tls = Some(lookup_tls(&kvs, root_c_as));
    }
    Ok(cfg)
}

// The TLS material of an https etcd: the root CAs (DER certificates, the system roots when there are none) and, for client
// certificate authentication (https://coreos.com/etcd/docs/latest/op-guide/security.html), the certificate and key files
// when both are set (they are read when the client connects).
fn lookup_tls(kvs: &config::KVS, root_c_as: Option<Vec<Vec<u8>>>) -> EtcdTls {
    let mut tls = EtcdTls::default();
    tls.ca_pem = root_c_as.map(|ders| pem_certificates(&ders)).unwrap_or_default();
    let etcd_client_cert_file = env::get_value(ENV_ETCD_CLIENT_CERT, &kvs.get_value(CLIENT_CERT));
    let etcd_client_cert_key = env::get_value(ENV_ETCD_CLIENT_CERT_KEY, &kvs.get_value(CLIENT_CERT_KEY));
    if etcd_client_cert_file != "" && etcd_client_cert_key != "" {
        tls.client_cert_file = etcd_client_cert_file;
        tls.client_key_file = etcd_client_cert_key;
    }
    tls
}

// DER certificates as one PEM bundle
pub(crate) fn pem_certificates(ders: &[Vec<u8>]) -> Vec<u8> {
    let mut out = String::new();
    for der in ders {
        out.push_str("-----BEGIN CERTIFICATE-----\n");
        let b64 = base64::engine::general_purpose::STANDARD.encode(der);
        for line in b64.as_bytes().chunks(64) {
            out.push_str(&String::from_utf8_lossy(line));
            out.push('\n');
        }
        out.push_str("-----END CERTIFICATE-----\n");
    }
    out.into_bytes()
}
