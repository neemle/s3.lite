use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use chrono::DateTime;
use serde_json::Value;
use std::path::PathBuf;
use crate::fi_canon::undecodable_notify_targets;

/// The sections of the config document that do not decode on their own (the whole document fails with one message).
fn undecodable_sections(parsed: &serde_json::Value) -> Vec<String> {
    let mut bad = Vec::new();
    for (k, val) in parsed.as_object().unwrap() {
        if k == "notify" {
            undecodable_notify_targets(val, &mut bad);
            continue;
        }
        let doc = serde_json::json!({"version": "33", k.clone(): val.clone()});
        if let Err(error) = serde_json::from_value::<ServerConfigV33>(doc) {
            bad.push(format!("{k}: {error}"));
        }
    }
    bad
}

fn assert_compression_section(config: &ServerConfigV33) {
    assert!(config.compression.enabled);
    assert_eq!(config.compression.extensions, vec![".txt".to_string(), ".log".to_string()]);
    assert_eq!(config.compression.mime_types, vec!["text/*".to_string(), "application/json".to_string()]);
}

/// The pre-KV server config (.minio.sys/config/config.json of releases before 2020) as the real Go struct serverConfigV33
/// marshals it (scripts/go_oracle/go/zz_oracle_legacysys_test.go): readConfigWithoutMigrate must be able to decode it, or the
/// whole persisted configuration is silently re-initialised.
#[test]
fn legacy_config_json_v33_written_by_go_decodes() {
    let raw = include_str!("../fixtures/go_legacy/config_v33.json");
    let mut parsed: serde_json::Value = serde_json::from_str(raw).unwrap();
    strip_json_nulls(&mut parsed);
    // find the sections that do not decode (the whole document fails with one message)
    let bad = undecodable_sections(&parsed);
    assert!(bad.is_empty(), "sections of the Go-written config.json that serverConfigV33 cannot decode: {bad:?}");
    let config: ServerConfigV33 = serde_json::from_value(parsed).unwrap_or_else(|error| panic!("serverConfigV33: {error}"));
    assert_eq!(config.version, "33");
    assert_eq!(config.region, "eu-west-1");
    assert_eq!(config.storage_class.standard.parity, 2);
    assert_eq!(config.storage_class.rrs.parity, 1);
    assert_compression_section(&config);
    let hook = config.notify.webhook.get("legacy").expect("webhook target legacy");
    assert!(hook.enable);
    assert_eq!(hook.auth_token, "legacy-token");
}
