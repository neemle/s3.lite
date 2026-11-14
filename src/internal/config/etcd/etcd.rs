//! PORT OF go-src/internal/config/etcd/etcd.go (182 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::internal::crypto;
use crate::pkg::env;
use crate::pkg::net as xnet;
// TODO(port): go.etcd.io/etcd/client/v3 -> assumed shim module `crate::pkg::etcd::clientv3` (e.g. wrapping the etcd-client crate)
use crate::pkg::etcd::clientv3;

// Default values used while communicating with etcd.
pub const defaultDialTimeout: Duration = Duration::from_secs(5);
pub const defaultDialKeepAlive: Duration = Duration::from_secs(30);

// etcd environment values
pub const Endpoints: &str = "endpoints";
pub const PathPrefix: &str = "path_prefix";
pub const CoreDNSPath: &str = "coredns_path";
pub const ClientCert: &str = "client_cert";
pub const ClientCertKey: &str = "client_cert_key";

pub const EnvEtcdEndpoints: &str = "MINIO_ETCD_ENDPOINTS";
pub const EnvEtcdPathPrefix: &str = "MINIO_ETCD_PATH_PREFIX";
pub const EnvEtcdCoreDNSPath: &str = "MINIO_ETCD_COREDNS_PATH";
pub const EnvEtcdClientCert: &str = "MINIO_ETCD_CLIENT_CERT";
pub const EnvEtcdClientCertKey: &str = "MINIO_ETCD_CLIENT_CERT_KEY";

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
// Go embeds clientv3.Config; here it is the `Config` field (promoted fields accessed via `.Config`).
#[derive(Clone, Default)]
pub struct Config {
    pub Enabled: bool,
    pub PathPrefix: String,
    pub CoreDNSPath: String,
    pub Config: clientv3::Config,
}

// New - initialize new etcd client.
pub async fn New(cfg: Config) -> Result<Option<clientv3::Client>> {
    if !cfg.Enabled {
        return Ok(None);
    }
    let mut cli = clientv3::New(cfg.Config.clone()).await?;
    cli.KV = clientv3::namespace::NewKV(cli.KV, &cfg.PathPrefix);
    cli.Watcher = clientv3::namespace::NewWatcher(cli.Watcher, &cfg.PathPrefix);
    cli.Lease = clientv3::namespace::NewLease(cli.Lease, &cfg.PathPrefix);
    Ok(Some(cli))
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
pub fn LookupConfig(kvs: &config::KVS, rootCAs: Option<Arc<rustls::RootCertStore>>) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::CheckValidKeys(config::EtcdSubSys, &kvs, &DefaultKVS, &[])?;

    let endpoints = env::Get(EnvEtcdEndpoints, &kvs.Get(Endpoints));
    if endpoints == "" {
        return Ok(cfg);
    }

    let (etcdEndpoints, etcdSecure) = parseEndpoints(&endpoints)?;

    cfg.Enabled = true;
    cfg.Config.DialTimeout = defaultDialTimeout;
    cfg.Config.DialKeepAliveTime = defaultDialKeepAlive;
    // Disable etcd client SDK logging, etcd client
    // incorrectly starts logging in unexpected data
    // format.
    // TODO(port): cfg.LogConfig = &zap.Config{Level: zap.NewAtomicLevelAt(zap.FatalLevel), Encoding: "console"}
    cfg.Config.Endpoints = etcdEndpoints;
    cfg.CoreDNSPath = env::Get(EnvEtcdCoreDNSPath, &kvs.Get(CoreDNSPath));
    // Default path prefix for all keys on etcd, other than CoreDNSPath.
    cfg.PathPrefix = env::Get(EnvEtcdPathPrefix, &kvs.Get(PathPrefix));
    if etcdSecure {
        // crypto/tls.Config{RootCAs: rootCAs, PreferServerCipherSuites: true, MinVersion: tls.VersionTLS12,
        //   NextProtos: ["http/1.1","h2"], ClientSessionCache: tls.NewLRUClientSessionCache(64), CipherSuites: crypto.TLSCiphersBackwardCompatible()}
        let mut tlsCfg = crate::internal::http::TlsConfig {
            RootCAs: rootCAs.map(|r| (*r).clone()),
            CipherSuites: crypto::TLSCiphersBackwardCompatible(),
            ClientSessionCache: 64,
            ..Default::default()
        };
        // This is only to support client side certificate authentication
        // https://coreos.com/etcd/docs/latest/op-guide/security.html
        let etcdClientCertFile = env::Get(EnvEtcdClientCert, &kvs.Get(ClientCert));
        let etcdClientCertKey = env::Get(EnvEtcdClientCertKey, &kvs.Get(ClientCertKey));
        if etcdClientCertFile != "" && etcdClientCertKey != "" {
            // GetClientCertificate: func(*tls.CertificateRequestInfo) { return tls.LoadX509KeyPair(cert, key) }
            tlsCfg.GetClientCertificate = Some(Arc::new(move || {
                crate::internal::config::LoadX509KeyPair(&etcdClientCertFile, &etcdClientCertKey).map(Arc::new)
            }));
        }
        let h2 = false; // the gRPC-gateway client speaks HTTP/1.1 only (NextProtos: http/1.1)
        cfg.Config.TLS = Some(Arc::new(crate::internal::http::NewClientConfig(&tlsCfg, h2)?));
    }
    Ok(cfg)
}
