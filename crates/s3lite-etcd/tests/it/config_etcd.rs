//! `internal::config::etcd`: the etcd sub-system (defaults, help, endpoint parsing, environment overrides, client
//! construction with the key namespace).
use crate::common::env_with;
use s3lite_config::internal::config::{KV, KVS};
use s3lite_etcd::internal::config::etcd::{self, Config};

fn kvs(pairs: &[(&str, &str)]) -> KVS {
    KVS(pairs
        .iter()
        .map(|(k, v)| KV {
            Key: k.to_string(),
            Value: v.to_string(),
            ..Default::default()
        })
        .collect())
}

#[test]
fn the_default_kvs_list_the_five_keys_with_the_coredns_default_path() {
    let got: Vec<(String, String)> = etcd::DefaultKVS
        .iter()
        .map(|kv| (kv.Key.clone(), kv.Value.clone()))
        .collect();
    let want = [
        ("endpoints", ""),
        ("path_prefix", ""),
        ("coredns_path", "/skydns"),
        ("client_cert", ""),
        ("client_cert_key", ""),
    ];
    assert_eq!(got, want.map(|(k, v)| (k.to_string(), v.to_string())));
}

#[test]
fn the_environment_variable_names_are_the_documented_ones() {
    assert_eq!(etcd::EnvEtcdEndpoints, "S3LITE_ETCD_ENDPOINTS");
    assert_eq!(etcd::EnvEtcdPathPrefix, "S3LITE_ETCD_PATH_PREFIX");
    assert_eq!(etcd::EnvEtcdCoreDNSPath, "S3LITE_ETCD_COREDNS_PATH");
    assert_eq!(etcd::EnvEtcdClientCert, "S3LITE_ETCD_CLIENT_CERT");
    assert_eq!(etcd::EnvEtcdClientCertKey, "S3LITE_ETCD_CLIENT_CERT_KEY");
}

#[test]
fn help_describes_every_key_and_marks_the_secrets_sensitive() {
    let help = &*etcd::Help;
    let keys: Vec<&str> = help.iter().map(|h| h.Key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "endpoints",
            "path_prefix",
            "coredns_path",
            "client_cert",
            "client_cert_key",
            "comment"
        ]
    );
    let by = |k: &str| help.iter().find(|h| h.Key == k).unwrap();
    assert!(by("endpoints").Sensitive && !by("endpoints").Optional);
    assert_eq!(by("endpoints").Type, "csv");
    assert!(by("client_cert").Sensitive && by("client_cert_key").Sensitive);
    assert!(by("path_prefix").Optional && !by("path_prefix").Sensitive);
    assert!(
        by("coredns_path").Description.contains("/skydns"),
        "{}",
        by("coredns_path").Description
    );
    assert_eq!(by("comment").Type, "sentence");
}

#[test]
fn enabled_follows_the_endpoints_value() {
    assert!(!etcd::Enabled(&kvs(&[])));
    assert!(!etcd::Enabled(&kvs(&[("endpoints", "")])));
    assert!(etcd::Enabled(&kvs(&[("endpoints", "http://e:2379")])));
}

#[test]
fn parse_endpoints_splits_on_commas_and_detects_https() {
    let (eps, secure) = etcd::parseEndpoints("http://a:2379,http://b:2379").unwrap();
    assert_eq!(eps, ["http://a:2379", "http://b:2379"]);
    assert!(!secure);
    let (eps, secure) = etcd::parseEndpoints("https://a:2379").unwrap();
    assert_eq!((eps.len(), secure), (1, true));
}

#[test]
fn parse_endpoints_rejects_http_after_https_but_not_the_other_way_round() {
    // Go parity: the mix is only detected when the https endpoint comes first (pinned, not endorsed)
    let err = etcd::parseEndpoints("https://a:2379,http://b:2379")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("all endpoints should be https or http: http://b:2379"),
        "{err}"
    );
    let (_, secure) = etcd::parseEndpoints("http://a:2379,https://b:2379").unwrap();
    assert!(secure, "a later https endpoint turns the whole list secure");
}

#[test]
fn parse_endpoints_rejects_what_is_not_an_http_url() {
    assert!(etcd::parseEndpoints("not a url").is_err());
    assert!(etcd::parseEndpoints("ftp://a:21").is_err());
    assert!(
        etcd::parseEndpoints("").is_err(),
        "the empty string is one empty endpoint"
    );
}

#[test]
fn lookup_without_endpoints_is_disabled() {
    let _e = env_with(&[]);
    let cfg = etcd::LookupConfig(&etcd::DefaultKVS, None).unwrap();
    assert!(!cfg.Enabled);
    assert!(cfg.Config.endpoints.is_empty());
}

#[test]
fn lookup_rejects_keys_the_subsystem_does_not_know() {
    let _e = env_with(&[]);
    let err = etcd::LookupConfig(&kvs(&[("bogus", "1")]), None)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("found invalid keys (bogus)") && err.contains("etcd"),
        "{err}"
    );
}

#[test]
fn lookup_fills_the_client_config_from_the_stored_values() {
    let _e = env_with(&[]);
    let stored = kvs(&[
        ("endpoints", "http://a:2379,http://b:2379"),
        ("path_prefix", "tenant1/"),
        ("coredns_path", "/dns"),
    ]);
    let cfg = etcd::LookupConfig(&stored, None).unwrap();
    assert!(cfg.Enabled);
    assert_eq!(cfg.Config.endpoints, ["http://a:2379", "http://b:2379"]);
    assert_eq!(cfg.PathPrefix, "tenant1/");
    assert_eq!(cfg.CoreDNSPath, "/dns");
    assert_eq!(cfg.Config.dial_timeout, etcd::defaultDialTimeout);
    assert_eq!(cfg.Config.keep_alive_time, etcd::defaultDialKeepAlive);
    assert_eq!(etcd::defaultDialTimeout.as_secs(), 5);
    assert_eq!(etcd::defaultDialKeepAlive.as_secs(), 30);
    assert!(cfg.Config.tls.is_none(), "plain http endpoints need no TLS");
}

#[test]
fn an_absent_coredns_path_is_empty_until_the_defaults_are_merged_in() {
    let _e = env_with(&[]);
    let cfg = etcd::LookupConfig(&kvs(&[("endpoints", "http://a:2379")]), None).unwrap();
    assert_eq!(cfg.CoreDNSPath, "");
    let mut merged = etcd::DefaultKVS.clone();
    merged.0.iter_mut().find(|kv| kv.Key == "endpoints").unwrap().Value = "http://a:2379".into();
    assert_eq!(etcd::LookupConfig(&merged, None).unwrap().CoreDNSPath, "/skydns");
}

#[test]
fn the_environment_wins_over_the_stored_values() {
    let _e = env_with(&[
        (etcd::EnvEtcdEndpoints, "http://env:2379"),
        (etcd::EnvEtcdPathPrefix, "envprefix/"),
        (etcd::EnvEtcdCoreDNSPath, "/envdns"),
    ]);
    let stored = kvs(&[
        ("endpoints", "http://stored:2379"),
        ("path_prefix", "stored/"),
        ("coredns_path", "/stored"),
    ]);
    let cfg = etcd::LookupConfig(&stored, None).unwrap();
    assert_eq!(cfg.Config.endpoints, ["http://env:2379"]);
    assert_eq!(cfg.PathPrefix, "envprefix/");
    assert_eq!(cfg.CoreDNSPath, "/envdns");
}

#[test]
fn the_environment_alone_enables_etcd() {
    let _e = env_with(&[(etcd::EnvEtcdEndpoints, "http://env:2379")]);
    let cfg = etcd::LookupConfig(&etcd::DefaultKVS, None).unwrap();
    assert!(cfg.Enabled);
    assert_eq!(cfg.Config.endpoints, ["http://env:2379"]);
}

#[test]
fn a_bad_endpoint_list_fails_the_lookup() {
    let _e = env_with(&[]);
    assert!(etcd::LookupConfig(&kvs(&[("endpoints", "https://a:1,http://b:1")]), None).is_err());
    assert!(etcd::LookupConfig(&kvs(&[("endpoints", "ftp://a")]), None).is_err());
}

#[test]
fn https_endpoints_get_tls_material_and_http_ones_none() {
    let _e = env_with(&[]);
    let cfg = etcd::LookupConfig(&kvs(&[("endpoints", "https://a:2379")]), None).unwrap();
    let tls = cfg.Config.tls.expect("https needs TLS");
    assert!(tls.ca_pem.is_empty(), "no root CAs given: the system roots");
    assert!(tls.client_cert_file.is_empty() && tls.client_key_file.is_empty(), "no client certificate configured");
}

#[test]
fn root_cas_travel_as_a_pem_bundle() {
    let _e = env_with(&[]);
    let cfg = etcd::LookupConfig(&kvs(&[("endpoints", "https://a:2379")]), Some(vec![vec![1u8, 2, 3], vec![4u8; 100]])).unwrap();
    let pem = String::from_utf8(cfg.Config.tls.unwrap().ca_pem).unwrap();
    assert_eq!(pem.matches("-----BEGIN CERTIFICATE-----").count(), 2);
    assert!(pem.contains("AQID\n"), "{pem}");
    assert!(pem.lines().all(|l| l.len() <= 64 || l.starts_with("-----")));
}

#[test]
fn a_client_certificate_pair_is_passed_on_when_both_files_are_set() {
    let _e = env_with(&[]);
    let stored = kvs(&[("endpoints", "https://a:2379"), ("client_cert", "/c.pem"), ("client_cert_key", "/k.pem")]);
    let tls = etcd::LookupConfig(&stored, None).unwrap().Config.tls.unwrap();
    assert_eq!((tls.client_cert_file.as_str(), tls.client_key_file.as_str()), ("/c.pem", "/k.pem"));
    // a certificate without its key (or the other way round) is ignored, like in Go
    let half = kvs(&[("endpoints", "https://a:2379"), ("client_cert", "/c.pem")]);
    assert!(etcd::LookupConfig(&half, None).unwrap().Config.tls.unwrap().client_cert_file.is_empty());
}

#[test]
fn client_certificate_variables_come_from_the_environment_too() {
    let _e = env_with(&[(etcd::EnvEtcdClientCert, "/c.pem"), (etcd::EnvEtcdClientCertKey, "/k.pem")]);
    let cfg = etcd::LookupConfig(&kvs(&[("endpoints", "https://a:2379")]), None).unwrap();
    assert_eq!(cfg.Config.tls.unwrap().client_cert_file, "/c.pem");
}

#[tokio::test]
async fn new_of_a_disabled_config_is_no_client() {
    assert!(etcd::New(Config::default()).await.unwrap().is_none());
}
