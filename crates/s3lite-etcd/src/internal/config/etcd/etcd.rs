//! PORT OF go-src/internal/config/etcd/etcd.go (182 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::client::{EtcdClient, EtcdConfig, EtcdTls};

// Default values used while communicating with etcd.
pub const defaultDialTimeout: Duration = Duration::from_secs(5);
pub const defaultDialKeepAlive: Duration = Duration::from_secs(30);

// etcd environment values
pub const Endpoints: &str = "endpoints";
pub const PathPrefix: &str = "path_prefix";
pub const CoreDNSPath: &str = "coredns_path";
pub const ClientCert: &str = "client_cert";
pub const ClientCertKey: &str = "client_cert_key";

pub const EnvEtcdEndpoints: &str = "S3LITE_ETCD_ENDPOINTS";
pub const EnvEtcdPathPrefix: &str = "S3LITE_ETCD_PATH_PREFIX";
pub const EnvEtcdCoreDNSPath: &str = "S3LITE_ETCD_COREDNS_PATH";
pub const EnvEtcdClientCert: &str = "S3LITE_ETCD_CLIENT_CERT";
pub const EnvEtcdClientCertKey: &str = "S3LITE_ETCD_CLIENT_CERT_KEY";

// DefaultKVS - default KV settings for etcd.
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
    config::KVS(vec![
        config::KV {
            Key: Endpoints.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: PathPrefix.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: CoreDNSPath.to_string(),
            Value: "/skydns".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: ClientCert.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: ClientCertKey.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
    ])
});

// Config - server etcd config.
#[derive(Clone, Default)]
pub struct Config {
    pub Enabled: bool,
    pub PathPrefix: String,
    pub CoreDNSPath: String,
    pub Config: EtcdConfig,
}

// New - initialize new etcd client: every key it touches lives below the path prefix.
pub async fn New(cfg: Config) -> Result<Option<EtcdClient>> {
    if !cfg.Enabled {
        return Ok(None);
    }
    Ok(Some(EtcdClient::connect(&cfg.Config, &cfg.PathPrefix).await?))
}

pub fn parseEndpoints(endpoints: &str) -> Result<(Vec<String>, bool)> {
    let etcdEndpoints: Vec<String> = endpoints.split(config::ValueSeparator).map(|s| s.to_string()).collect();

    let mut etcdSecure: bool = false;
    for endpoint in &etcdEndpoints {
        let u = xnet::ParseHTTPURL(endpoint)?;
        if etcdSecure && u.Scheme.as_str() == "http" {
            return Err(config::Errorf(&format!("all endpoints should be https or http: {}", endpoint)).into());
        }
        // If one of the endpoint is https, we will use https directly.
        etcdSecure = etcdSecure || u.Scheme.as_str() == "https";
    }

    Ok((etcdEndpoints, etcdSecure))
}

// Enabled returns if etcd is enabled.
pub fn Enabled(kvs: &config::KVS) -> bool {
    let endpoints = kvs.Get(Endpoints);
    endpoints != ""
}

// LookupConfig - Initialize new etcd config.
pub fn LookupConfig(kvs: &config::KVS, rootCAs: Option<Vec<Vec<u8>>>) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::CheckValidKeys(config::EtcdSubSys, &kvs, &DefaultKVS, &[])?;

    let endpoints = env::Get(EnvEtcdEndpoints, &kvs.Get(Endpoints));
    if endpoints == "" {
        return Ok(cfg);
    }

    let (etcdEndpoints, etcdSecure) = parseEndpoints(&endpoints)?;

    cfg.Enabled = true;
    cfg.Config.dial_timeout = defaultDialTimeout;
    cfg.Config.keep_alive_time = defaultDialKeepAlive;
    cfg.Config.keep_alive_timeout = defaultDialTimeout;
    // Disable etcd client SDK logging, etcd client
    // incorrectly starts logging in unexpected data
    // format.
    // TODO(port): cfg.LogConfig = &zap.Config{Level: zap.NewAtomicLevelAt(zap.FatalLevel), Encoding: "console"}
    cfg.Config.endpoints = etcdEndpoints;
    cfg.CoreDNSPath = env::Get(EnvEtcdCoreDNSPath, &kvs.Get(CoreDNSPath));
    // Default path prefix for all keys on etcd, other than CoreDNSPath.
    cfg.PathPrefix = env::Get(EnvEtcdPathPrefix, &kvs.Get(PathPrefix));
    if etcdSecure {
        cfg.Config.tls = Some(lookupTLS(&kvs, rootCAs)?);
    }
    Ok(cfg)
}

// The TLS material of an https etcd: the root CAs (DER certificates, the system roots when there are none) and, for client
// certificate authentication (https://coreos.com/etcd/docs/latest/op-guide/security.html), the certificate and key files
// when both are set (they are read when the client connects).
fn lookupTLS(kvs: &config::KVS, rootCAs: Option<Vec<Vec<u8>>>) -> Result<EtcdTls> {
    let mut tls = EtcdTls::default();
    tls.ca_pem = rootCAs.map(|ders| pemCertificates(&ders)).unwrap_or_default();
    let etcdClientCertFile = env::Get(EnvEtcdClientCert, &kvs.Get(ClientCert));
    let etcdClientCertKey = env::Get(EnvEtcdClientCertKey, &kvs.Get(ClientCertKey));
    if etcdClientCertFile != "" && etcdClientCertKey != "" {
        tls.client_cert_file = etcdClientCertFile;
        tls.client_key_file = etcdClientCertKey;
    }
    Ok(tls)
}

// DER certificates as one PEM bundle
pub fn pemCertificates(ders: &[Vec<u8>]) -> Vec<u8> {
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
