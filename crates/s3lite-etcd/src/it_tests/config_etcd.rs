//! `internal::config::etcd`: the etcd sub-system (defaults, help, endpoint parsing, environment overrides, client
//! construction with the key namespace).
use crate::it_tests::common::env_with;
use s3lite_config::internal::config::{KV, KVS};
use crate::internal::config::etcd::{self, Config};

fn kvs(pairs: &[(&str, &str)]) -> KVS {
    KVS(pairs
        .iter()
        .map(|(k, value)| KV {
            key: k.to_string(),
            value: value.to_string(),
            ..Default::default()
        })
        .collect())
}

#[test]
fn the_default_kvs_list_the_five_keys_with_the_coredns_default_path() {
    let got: Vec<(String, String)> = etcd::DEFAULT_KVS
        .iter()
        .map(|kv| (kv.key.clone(), kv.value.clone()))
        .collect();
    let want = [
        ("endpoints", ""),
        ("path_prefix", ""),
        ("coredns_path", "/skydns"),
        ("client_cert", ""),
        ("client_cert_key", ""),
    ];
    assert_eq!(got, want.map(|(k, value)| (k.to_string(), value.to_string())));
}

#[test]
fn the_environment_variable_names_are_the_documented_ones() {
    assert_eq!(etcd::ENV_ETCD_ENDPOINTS, "S3LITE_ETCD_ENDPOINTS");
    assert_eq!(etcd::ENV_ETCD_PATH_PREFIX, "S3LITE_ETCD_PATH_PREFIX");
    assert_eq!(etcd::ENV_ETCD_CORE_DNS_PATH, "S3LITE_ETCD_COREDNS_PATH");
    assert_eq!(etcd::ENV_ETCD_CLIENT_CERT, "S3LITE_ETCD_CLIENT_CERT");
    assert_eq!(etcd::ENV_ETCD_CLIENT_CERT_KEY, "S3LITE_ETCD_CLIENT_CERT_KEY");
}

#[test]
fn help_describes_every_key_and_marks_the_secrets_sensitive() {
    let help = &*etcd::HELP;
    let keys: Vec<&str> = help.iter().map(|help_entry| help_entry.key.as_str()).collect();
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
    let by = |k: &str| help.iter().find(|help_entry| help_entry.key == k).unwrap();
    assert!(by("endpoints").sensitive && !by("endpoints").optional);
    assert_eq!(by("endpoints").type_, "csv");
    assert!(by("client_cert").sensitive && by("client_cert_key").sensitive);
    assert!(by("path_prefix").optional && !by("path_prefix").sensitive);
    assert!(
        by("coredns_path").description.contains("/skydns"),
        "{}",
        by("coredns_path").description
    );
    assert_eq!(by("comment").type_, "sentence");
}

#[test]
fn enabled_follows_the_endpoints_value() {
    assert!(!etcd::enabled(&kvs(&[])));
    assert!(!etcd::enabled(&kvs(&[("endpoints", "")])));
    assert!(etcd::enabled(&kvs(&[("endpoints", "http://e:2379")])));
}

#[test]
fn parse_endpoints_splits_on_commas_and_detects_https() {
    let (eps, secure) = etcd::parse_endpoints("http://a:2379,http://b:2379").unwrap();
    assert_eq!(eps, ["http://a:2379", "http://b:2379"]);
    assert!(!secure);
    let (eps, secure) = etcd::parse_endpoints("https://a:2379").unwrap();
    assert_eq!((eps.len(), secure), (1, true));
}

#[test]
fn parse_endpoints_rejects_http_after_https_but_not_the_other_way_round() {
    // Go parity: the mix is only detected when the https endpoint comes first (pinned, not endorsed)
    let error = etcd::parse_endpoints("https://a:2379,http://b:2379")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("all endpoints should be https or http: http://b:2379"),
        "{error}"
    );
    let (_, secure) = etcd::parse_endpoints("http://a:2379,https://b:2379").unwrap();
    assert!(secure, "a later https endpoint turns the whole list secure");
}

#[test]
fn parse_endpoints_rejects_what_is_not_an_http_url() {
    assert!(etcd::parse_endpoints("not a url").is_err());
    assert!(etcd::parse_endpoints("ftp://a:21").is_err());
    assert!(
        etcd::parse_endpoints("").is_err(),
        "the empty string is one empty endpoint"
    );
}

#[test]
fn lookup_without_endpoints_is_disabled() {
    let _e = env_with(&[]);
    let cfg = etcd::lookup_config(&etcd::DEFAULT_KVS, None).unwrap();
    assert!(!cfg.enabled);
    assert!(cfg.config.endpoints.is_empty());
}

#[test]
fn lookup_rejects_keys_the_subsystem_does_not_know() {
    let _e = env_with(&[]);
    let error = etcd::lookup_config(&kvs(&[("bogus", "1")]), None)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("found invalid keys (bogus)") && error.contains("etcd"),
        "{error}"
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
    let cfg = etcd::lookup_config(&stored, None).unwrap();
    assert!(cfg.enabled);
    assert_eq!(cfg.config.endpoints, ["http://a:2379", "http://b:2379"]);
    assert_eq!(cfg.path_prefix, "tenant1/");
    assert_eq!(cfg.core_dns_path, "/dns");
    assert_eq!(cfg.config.dial_timeout, etcd::DEFAULT_DIAL_TIMEOUT);
    assert_eq!(cfg.config.keep_alive_time, etcd::DEFAULT_DIAL_KEEP_ALIVE);
    assert_eq!(etcd::DEFAULT_DIAL_TIMEOUT.as_secs(), 5);
    assert_eq!(etcd::DEFAULT_DIAL_KEEP_ALIVE.as_secs(), 30);
    assert!(cfg.config.tls.is_none(), "plain http endpoints need no TLS");
}

#[test]
fn an_absent_coredns_path_is_empty_until_the_defaults_are_merged_in() {
    let _e = env_with(&[]);
    let config = etcd::lookup_config(&kvs(&[("endpoints", "http://a:2379")]), None).unwrap();
    assert_eq!(config.core_dns_path, "");
    let mut merged = etcd::DEFAULT_KVS.clone();
    merged.0.iter_mut().find(|kv| kv.key == "endpoints").unwrap().value = "http://a:2379".into();
    assert_eq!(etcd::lookup_config(&merged, None).unwrap().core_dns_path, "/skydns");
}

#[test]
fn the_environment_wins_over_the_stored_values() {
    let _e = env_with(&[
        (etcd::ENV_ETCD_ENDPOINTS, "http://env:2379"),
        (etcd::ENV_ETCD_PATH_PREFIX, "envprefix/"),
        (etcd::ENV_ETCD_CORE_DNS_PATH, "/envdns"),
    ]);
    let stored = kvs(&[
        ("endpoints", "http://stored:2379"),
        ("path_prefix", "stored/"),
        ("coredns_path", "/stored"),
    ]);
    let cfg = etcd::lookup_config(&stored, None).unwrap();
    assert_eq!(cfg.config.endpoints, ["http://env:2379"]);
    assert_eq!(cfg.path_prefix, "envprefix/");
    assert_eq!(cfg.core_dns_path, "/envdns");
}

#[test]
fn the_environment_alone_enables_etcd() {
    let _e = env_with(&[(etcd::ENV_ETCD_ENDPOINTS, "http://env:2379")]);
    let cfg = etcd::lookup_config(&etcd::DEFAULT_KVS, None).unwrap();
    assert!(cfg.enabled);
    assert_eq!(cfg.config.endpoints, ["http://env:2379"]);
}

#[test]
fn a_bad_endpoint_list_fails_the_lookup() {
    let _e = env_with(&[]);
    assert!(etcd::lookup_config(&kvs(&[("endpoints", "https://a:1,http://b:1")]), None).is_err());
    assert!(etcd::lookup_config(&kvs(&[("endpoints", "ftp://a")]), None).is_err());
}

#[test]
fn https_endpoints_get_tls_material_and_http_ones_none() {
    let _e = env_with(&[]);
    let cfg = etcd::lookup_config(&kvs(&[("endpoints", "https://a:2379")]), None).unwrap();
    let tls = cfg.config.tls.expect("https needs TLS");
    assert!(tls.ca_pem.is_empty(), "no root CAs given: the system roots");
    assert!(tls.client_cert_file.is_empty() && tls.client_key_file.is_empty(), "no client certificate configured");
}

#[test]
fn root_cas_travel_as_a_pem_bundle() {
    let _e = env_with(&[]);
    let cfg = etcd::lookup_config(&kvs(&[("endpoints", "https://a:2379")]), Some(vec![vec![1u8, 2, 3], vec![4u8; 100]])).unwrap();
    let pem = String::from_utf8(cfg.config.tls.unwrap().ca_pem).unwrap();
    assert_eq!(pem.matches("-----BEGIN CERTIFICATE-----").count(), 2);
    assert!(pem.contains("AQID\n"), "{pem}");
    assert!(pem.lines().all(|line| line.len() <= 64 || line.starts_with("-----")));
}

#[test]
fn a_client_certificate_pair_is_passed_on_when_both_files_are_set() {
    let _e = env_with(&[]);
    let stored = kvs(&[("endpoints", "https://a:2379"), ("client_cert", "/c.pem"), ("client_cert_key", "/k.pem")]);
    let tls = etcd::lookup_config(&stored, None).unwrap().config.tls.unwrap();
    assert_eq!((tls.client_cert_file.as_str(), tls.client_key_file.as_str()), ("/c.pem", "/k.pem"));
    // a certificate without its key (or the other way round) is ignored, like in Go
    let half = kvs(&[("endpoints", "https://a:2379"), ("client_cert", "/c.pem")]);
    assert!(etcd::lookup_config(&half, None).unwrap().config.tls.unwrap().client_cert_file.is_empty());
}

#[test]
fn client_certificate_variables_come_from_the_environment_too() {
    let _e = env_with(&[(etcd::ENV_ETCD_CLIENT_CERT, "/c.pem"), (etcd::ENV_ETCD_CLIENT_CERT_KEY, "/k.pem")]);
    let cfg = etcd::lookup_config(&kvs(&[("endpoints", "https://a:2379")]), None).unwrap();
    assert_eq!(cfg.config.tls.unwrap().client_cert_file, "/c.pem");
}

#[tokio::test]
async fn new_of_a_disabled_config_is_no_client() {
    assert!(etcd::new(Config::default()).await.unwrap().is_none());
}

#[tokio::test]
async fn new_of_an_enabled_config_connects_below_the_path_prefix() {
    let fake = crate::it_tests::fake_etcd::FakeEtcd::start().await;
    let config = crate::EtcdConfig { endpoints: vec![fake.endpoint().to_string()], dial_timeout: std::time::Duration::from_secs(5), ..Default::default() };
    let client = etcd::new(Config { enabled: true, path_prefix: "ns/".into(), config, ..Default::default() }).await.unwrap().expect("an enabled etcd is a client");
    client.put("k", b"v", None).await.unwrap();
    assert_eq!(fake.value("ns/k").as_deref(), Some(&b"v"[..]));
}

#[tokio::test]
async fn new_of_an_enabled_config_without_a_reachable_etcd_is_an_error() {
    let config = crate::it_tests::common::cfg_for(&crate::it_tests::common::dead_endpoint());
    assert!(etcd::new(Config { enabled: true, config, ..Default::default() }).await.is_err());
}

#[test]
fn several_https_endpoints_are_all_secure() {
    let (endpoints, secure) = etcd::parse_endpoints("https://a:2379,https://b:2379").unwrap();
    assert_eq!(endpoints, vec!["https://a:2379", "https://b:2379"]);
    assert!(secure);
}
