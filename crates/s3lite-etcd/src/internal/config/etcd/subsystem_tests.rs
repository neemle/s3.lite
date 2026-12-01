use super::*;
use crate::internal::config::{KV, KVS};
use s3lite_kernel::pkg::envname::{drop_override, override_var};
use std::time::Duration;

fn settings(pairs: &[(&str, &str)]) -> KVS {
    KVS(pairs
        .iter()
        .map(|&(key, value)| KV {
            key: key.to_owned(),
            value: value.to_owned(),
            ..Default::default()
        })
        .collect())
}

fn clear_deployment_settings() -> impl Drop {
    let names = [
        ENV_ETCD_ENDPOINTS,
        ENV_ETCD_PATH_PREFIX,
        ENV_ETCD_CORE_DNS_PATH,
        ENV_ETCD_CLIENT_CERT,
        ENV_ETCD_CLIENT_CERT_KEY,
    ];
    let spellings: Vec<_> = names
        .iter()
        .flat_map(|name| {
            [
                name.to_string(),
                name.replacen("S3LITE_", "MINIO_", 1),
                name.replacen("S3LITE_", "SILO_", 1),
            ]
        })
        .collect();
    for spelling in &spellings {
        override_var(spelling, None);
    }
    scopeguard::guard(spellings, |spellings| {
        for spelling in &spellings {
            drop_override(spelling);
        }
    })
}

#[test]
fn lookup_resolves_etcd_environment_and_tls_settings_without_dialing() {
    let _environment = clear_deployment_settings();
    assert!(!lookup_config(&DEFAULT_KVS, None).unwrap().enabled);
    assert!(!enabled(&DEFAULT_KVS));
    assert!(lookup_config(&settings(&[("endponts", "https://db.example")]), None).is_err());
    assert!(lookup_config(&settings(&[("endpoints", "ftp://db.example")]), None).is_err());

    let plain = settings(&[("endpoints", "http://db.example:2379,http://backup.example:2379")]);
    assert!(enabled(&plain));
    let plain_config = lookup_config(&plain, None).unwrap();
    assert_eq!(
        plain_config.config.endpoints,
        ["http://db.example:2379", "http://backup.example:2379"]
    );
    assert!(plain_config.config.tls.is_none());
    assert_eq!(plain_config.config.dial_timeout, Duration::from_secs(5));
    verify_tls_overrides(&plain);
}

fn verify_tls_overrides(plain: &KVS) {
    override_var(ENV_ETCD_ENDPOINTS, Some("https://db.example:2379"));
    override_var(ENV_ETCD_PATH_PREFIX, Some("/team"));
    override_var(ENV_ETCD_CORE_DNS_PATH, Some("/zone"));
    let anonymous = lookup_config(plain, None).unwrap();
    assert!(anonymous.config.tls.unwrap().client_cert_file.is_empty());
    override_var(ENV_ETCD_CLIENT_CERT, Some("client.pem"));
    let incomplete = lookup_config(plain, None).unwrap();
    assert!(incomplete.config.tls.unwrap().client_cert_file.is_empty());
    override_var(ENV_ETCD_CLIENT_CERT_KEY, Some("client-key.pem"));

    let secure = lookup_config(plain, Some(vec![b"certificate".to_vec()])).unwrap();
    assert_eq!(
        (secure.path_prefix.as_str(), secure.core_dns_path.as_str()),
        ("/team", "/zone")
    );
    assert_eq!(secure.config.endpoints, ["https://db.example:2379"]);
    assert_eq!(secure.config.keep_alive_time, Duration::from_secs(30));
    let tls = secure.config.tls.unwrap();
    assert_eq!(
        (tls.client_cert_file.as_str(), tls.client_key_file.as_str()),
        ("client.pem", "client-key.pem")
    );
    assert_eq!(
        tls.ca_pem,
        b"-----BEGIN CERTIFICATE-----\nY2VydGlmaWNhdGU=\n-----END CERTIFICATE-----\n"
    );
}

#[test]
fn etcd_help_describes_the_options_and_marks_certificates_sensitive() {
    let paths: Vec<_> = HELP.iter().filter(|key| key.type_ == "path").collect();
    assert_eq!(paths.len(), 4);
    assert!(
        paths
            .iter()
            .any(|key| key.key == "coredns_path" && key.description.contains("/skydns"))
    );
    assert!(paths.iter().any(|key| key.key == "client_cert_key" && key.sensitive));
    assert!(
        HELP.iter()
            .any(|key| key.key == "endpoints" && key.type_ == "csv" && key.sensitive)
    );
}

#[tokio::test]
async fn subsystem_construction_skips_disabled_config_and_reports_invalid_enabled_config() {
    assert!(new(Config::default()).await.unwrap().is_none());
    let invalid = Config {
        enabled: true,
        ..Default::default()
    };
    assert!(
        new(invalid)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("empty endpoints")
    );
}
