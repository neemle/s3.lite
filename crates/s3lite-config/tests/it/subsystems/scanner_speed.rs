use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config;
use s3lite_config::internal::config::{KVS, compress, drive, heal, ilm, scanner};
use std::time::Duration;
use crate::subsystems::compress_heal::{scanner_with, with};

#[test]
fn scanner_speed_presets() {
    let _e = clean();
    let presets = [
        ("fastest", 0.0, Duration::ZERO, Duration::from_secs(1)),
        ("fast", 1.0, Duration::from_millis(100), Duration::from_secs(60)),
        ("default", 2.0, Duration::from_secs(1), Duration::from_secs(60)),
        ("slow", 10.0, Duration::from_secs(15), Duration::from_secs(60)),
        ("slowest", 100.0, Duration::from_secs(15), Duration::from_secs(1800)),
    ];
    for (name, delay, wait, cycle) in presets {
        let test_scanner_with = scanner_with(&[("speed", name)]).unwrap();
        assert_eq!((test_scanner_with.delay, test_scanner_with.max_wait, test_scanner_with.cycle), (delay, wait, cycle), "{name}");
        assert_eq!((test_scanner_with.excess_versions, test_scanner_with.excess_folders, test_scanner_with.idle_mode), (100, 50000, 0));
    }
    let error = scanner_with(&[("speed", "warp")]).unwrap_err().to_string();
    assert!(error.contains("unknown 'warp' value"), "{error}");
}

#[test]
fn scanner_idle_speed_and_excess_alerts() {
    let _e = clean();
    assert_eq!(scanner_with(&[("idle_speed", "on")]).unwrap().idle_mode, 0);
    assert_eq!(scanner_with(&[("idle_speed", "off")]).unwrap().idle_mode, 1);
    assert!(scanner_with(&[("idle_speed", "sometimes")]).unwrap_err().to_string().contains("unknown value"));
    let config = scanner_with(&[("alert_excess_versions", "5"), ("alert_excess_folders", "6")]).unwrap();
    assert_eq!((config.excess_versions, config.excess_folders), (5, 6));
    assert!(scanner_with(&[("alert_excess_versions", "x")]).is_err());
    assert!(scanner_with(&[("alert_excess_folders", "x")]).is_err());
    assert!(scanner_with(&[("bogus", "1")]).is_err());
    drop(_e);
    let _e = env_with(&[("S3LITE_SCANNER_SPEED", "fast"), ("S3LITE_SCANNER_IDLE_SPEED", "off"), ("S3LITE_SCANNER_ALERT_EXCESS_VERSIONS", "9"), ("S3LITE_SCANNER_ALERT_EXCESS_FOLDERS", "8")]);
    let config = scanner::lookup_config(&scanner::DEFAULT_KVS).unwrap();
    assert_eq!((config.delay, config.idle_mode, config.excess_versions, config.excess_folders), (1.0, 1, 9, 8));
}

#[test]
fn scanner_deprecated_settings_are_validated() {
    let _e = clean();
    // deprecated delay/max_wait/cycle are read (and validated) while the speed is the default one
    scanner_with(&[("delay", "3"), ("max_wait", "2s"), ("cycle", "5m")]).unwrap();
    scanner_with(&[("delay", "x")]).unwrap();
    assert!(scanner_with(&[("delay", "x"), ("max_wait", "2s")]).is_err());
    assert!(scanner_with(&[("delay", "3"), ("max_wait", "x")]).is_err());
    assert!(scanner_with(&[("delay", "3"), ("max_wait", "2s"), ("cycle", "x")]).is_err());
    // a non-default speed skips them
    scanner_with(&[("speed", "fast"), ("delay", "x"), ("max_wait", "x")]).unwrap();
    drop(_e);
    let _e = env_with(&[("S3LITE_CRAWLER_DELAY", "4"), ("S3LITE_CRAWLER_MAX_WAIT", "3s")]);
    scanner_with(&[("delay", "1"), ("max_wait", "1s")]).unwrap();
    let mut cfg = scanner::Config::default();
    scanner::lookup_deprecated_scanner_config(&scanner_kvs_deprecated(), &mut cfg).unwrap();
    assert_eq!((cfg.delay, cfg.max_wait, cfg.cycle), (4.0, Duration::from_secs(3), Duration::from_secs(60)));
    drop(_e);
    let _e = env_with(&[("S3LITE_SCANNER_DELAY", "6"), ("S3LITE_SCANNER_MAX_WAIT", "7s"), ("S3LITE_SCANNER_CYCLE", "2m")]);
    let mut cfg = scanner::Config::default();
    scanner::lookup_deprecated_scanner_config(&scanner::DEFAULT_KVS, &mut cfg).unwrap();
    assert_eq!((cfg.delay, cfg.max_wait, cfg.cycle), (6.0, Duration::from_secs(7), Duration::from_secs(120)));
    assert!(scanner::HELP.lookup("speed").1);
}

fn scanner_kvs_deprecated() -> KVS {
    with(&scanner::DEFAULT_KVS, &[("delay", "1"), ("max_wait", "1s")])
}

// ---- server ----

#[test]
fn server_config_file_forms() {
    // the keys of the removed console and FTP/SFTP gateways ("console-address", "options") in an old file are ignored
    let json = r#"{"version":"v1","rootUser":"u","rootPassword":"p","address":":9000","console-address":":9001","certs-dir":"/c",
        "options":{"ftp":{"address":":8021"},"sftp":{"address":":8022"}},
        "pools":[["http://h{1...4}/d"]]}"#;
    let v1: config::ServerConfigV1 = serde_json::from_str(json).unwrap();
    assert_eq!(v1.server_config_version.version, "v1");
    assert_eq!(v1.server_config_common.addr, ":9000");
    assert_eq!(v1.server_config_common.certs_dir, "/c");
    assert_eq!(v1.pools, vec![vec!["http://h{1...4}/d".to_string()]]);
    let v2: config::ServerConfig = serde_json::from_str(r#"{"version":"v2","pools":[{"args":["/d{1...4}"],"set-drive-count":4}]}"#).unwrap();
    assert_eq!((v2.pools[0].args.clone(), v2.pools[0].set_drive_count), (vec!["/d{1...4}".to_string()], 4));
    let back = serde_json::to_value(&v1).unwrap();
    assert_eq!(back["rootUser"], "u", "flattened sections serialize at the top level");
    assert!(back.get("options").is_none() && back.get("console-address").is_none());
    let empty: config::ServerConfig = serde_json::from_str("{}").unwrap();
    assert!(empty.pools.is_empty());
    let _ = kvs(&[]);
}
