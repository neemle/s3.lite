//! `compress`, `drive`, `heal`, `ilm`, `scanner` and `server`: defaults, overrides and errors.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, compress, drive, heal, ilm, scanner, KVS};
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, v) in pairs {
        k.set(key, v);
    }
    k
}

// ---- compress ----

fn compress_with(pairs: &[(&str, &str)]) -> anyhow::Result<compress::Config> {
    compress::lookup_config(&with(&compress::DEFAULT_KVS, pairs))
}

#[test]
fn compress_disabled_by_default() {
    let _e = clean();
    let c = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(!c.enabled && !c.allow_encrypted);
    assert!(c.extensions.is_empty() && c.mime_types.is_empty(), "lists are only read when enabled");
    // an empty KVS has no enable value: tolerated as disabled
    assert!(!compress::lookup_config(&KVS::default()).unwrap().enabled);
}

#[test]
fn compress_enabled_with_lists_from_the_kvs() {
    let _e = clean();
    let c = compress_with(&[("enable", "on"), ("extensions", ".txt,.csv"), ("mime_types", "text/*,application/json")]).unwrap();
    assert!(c.enabled && !c.allow_encrypted);
    assert_eq!(c.extensions, vec![".txt", ".csv"]);
    assert_eq!(c.mime_types, vec!["text/*", "application/json"]);
    let c = compress_with(&[("enable", "on"), ("allow_encryption", "on")]).unwrap();
    assert!(c.allow_encrypted);
    assert_eq!(c.extensions, compress::DEFAULT_EXTENSIONS.split(',').collect::<Vec<_>>());
}

#[test]
fn compress_env_names_current_and_legacy() {
    let _e = env_with(&[("S3LITE_COMPRESSION_ENABLE", "on"), ("S3LITE_COMPRESSION_ALLOW_ENCRYPTION", "on"), ("S3LITE_COMPRESSION_EXTENSIONS", ".a"), ("S3LITE_COMPRESSION_MIME_TYPES", "x/y")]);
    let c = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(c.enabled && c.allow_encrypted);
    assert_eq!((c.extensions, c.mime_types), (vec![".a".to_string()], vec!["x/y".to_string()]));
    drop(_e);
    let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), ("S3LITE_COMPRESS_ALLOW_ENCRYPTION", "on"), ("S3LITE_COMPRESS_MIME_TYPES", "m/one")]);
    let c = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(c.enabled && c.allow_encrypted);
    assert_eq!(c.mime_types, vec!["m/one"]);
    drop(_e);
    let _e = env_with(&[("S3LITE_COMPRESS", "on"), ("S3LITE_COMPRESS_MIMETYPES", "m/two")]);
    let c = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(c.enabled);
    assert_eq!(c.mime_types, vec!["m/two"]);
}

#[test]
fn compress_legacy_extensions_env_is_honoured() {
    // S3LITE_COMPRESS_EXTENSIONS used to be parsed from the wrong variable and always failed
    let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), ("S3LITE_COMPRESS_EXTENSIONS", ".legacy,.old")]);
    let c = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert_eq!(c.extensions, vec![".legacy", ".old"]);
}

#[test]
fn compress_rejects_bad_lists_and_flags() {
    let _e = clean();
    for (k, v, want) in [
        ("extensions", ",", "cannot be empty"),
        ("extensions", "/", "cannot be '/'"),
        ("mime_types", ",,", "cannot be empty"),
        ("mime_types", "/", "cannot be '/'"),
    ] {
        let error = compress_with(&[("enable", "on"), (k, v)]).unwrap_err().to_string();
        assert!(error.contains(want) && error.contains("Invalid S3LITE_COMPRESSION_"), "{k}={v}: {error}");
    }
    assert!(compress_with(&[("enable", "maybe")]).is_err());
    assert!(compress_with(&[("enable", "on"), ("allow_encryption", "maybe")]).is_err());
    assert!(compress_with(&[("bogus", "1")]).is_err());
    drop(_e);
    for (var, want) in [
        ("S3LITE_COMPRESS_EXTENSIONS", "S3LITE_COMPRESS_EXTENSIONS"),
        ("S3LITE_COMPRESS_MIMETYPES", "S3LITE_COMPRESS_MIMETYPES"),
        ("S3LITE_COMPRESS_MIME_TYPES", "S3LITE_COMPRESS_MIME_TYPES"),
    ] {
        let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), (var, "/")]);
        let error = compress::lookup_config(&compress::DEFAULT_KVS).unwrap_err().to_string();
        assert!(error.contains(want), "{var}: {error}");
    }
}

#[test]
fn compress_include_parser_and_migration() {
    assert_eq!(compress::parse_compress_includes("a,b").unwrap(), vec!["a", "b"]);
    assert!(compress::parse_compress_includes("a,").is_err());
    let mut c = config::Config::default();
    compress::set_compression_config(&mut c, compress::Config::default());
    assert!(c.is_empty(), "disabled settings are not migrated");
    compress::set_compression_config(&mut c, compress::Config { enabled: true, extensions: vec![".a".into(), ".b".into()], mime_types: vec!["x/*".into()], ..Default::default() });
    let k = c.kv("compression", "_");
    assert_eq!((k.get_value("enable").as_str(), k.get_value("extensions").as_str(), k.get_value("mime_types").as_str()), ("on", ".a,.b", "x/*"));
    assert!(compress::HELP.lookup("extensions").1);
    let json = serde_json::to_value(compress::Config::default()).unwrap();
    assert_eq!(json["enabled"], false);
}

// ---- drive ----

#[test]
fn drive_timeouts() {
    let _e = clean();
    let c = drive::lookup_config(&drive::DEFAULT_KVS).unwrap();
    assert_eq!(c.get_max_timeout(), Duration::from_secs(30));
    let c = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", "45s")])).unwrap();
    assert_eq!(c.get_op_timeout(), Duration::from_secs(45));
    // unparsable or sub-second values fall back to 30s
    for v in ["x", "100ms"] {
        let c = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", v)])).unwrap();
        assert_eq!(c.max_timeout, Duration::from_secs(30), "{v}");
    }
    let c = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", "")])).unwrap();
    assert_eq!(c.max_timeout, Duration::from_secs(30));
    assert!(drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("bogus", "1")])).is_err());
    assert!(drive::HELP_DRIVE.lookup("max_timeout").1);
}

#[test]
fn drive_env_names_and_get_max_timeout() {
    let _e = env_with(&[("S3LITE_DRIVE_MAX_TIMEOUT", "50s")]);
    assert_eq!(drive::lookup_config(&drive::DEFAULT_KVS).unwrap().max_timeout, Duration::from_secs(50));
    drop(_e);
    let _e = env_with(&[("_S3LITE_DRIVE_MAX_TIMEOUT", "70s")]);
    assert_eq!(drive::lookup_config(&drive::DEFAULT_KVS).unwrap().max_timeout, Duration::from_secs(70));
    assert_eq!(drive::get_max_timeout(Duration::from_millis(500)), Duration::from_secs(70), "small values use the legacy env default");
    assert_eq!(drive::get_max_timeout(Duration::from_secs(5)), Duration::from_secs(5));
    drop(_e);
    let _e = env_with(&[("_S3LITE_DISK_MAX_TIMEOUT", "80s")]);
    assert_eq!(drive::get_max_timeout(Duration::ZERO), Duration::from_secs(80));
    drop(_e);
    let _e = env_with(&[("_S3LITE_DISK_MAX_TIMEOUT", "nonsense")]);
    assert_eq!(drive::get_max_timeout(Duration::ZERO), Duration::from_secs(30));
    drop(_e);
    let _e = clean();
    assert_eq!(drive::get_max_timeout(Duration::ZERO), Duration::from_secs(30));
    let mut c = drive::Config::default();
    c.update(drive::Config { max_timeout: Duration::from_secs(9) }).unwrap();
    assert_eq!(c.get_max_timeout(), Duration::from_secs(9));
    assert!(serde_json::to_value(&c).unwrap()["maxTimeout"].is_object());
}

// ---- heal ----

fn heal_with(pairs: &[(&str, &str)]) -> anyhow::Result<heal::Config> {
    heal::lookup_config(&with(&heal::DEFAULT_KVS, pairs))
}

#[test]
fn heal_defaults_and_values() {
    let _e = clean();
    let c = heal::lookup_config(&heal::DEFAULT_KVS).unwrap();
    assert_eq!((c.bitrot.as_str(), c.io_count, c.drive_workers), ("off", 100, -1));
    assert_eq!(c.sleep, Duration::from_millis(250));
    let c = heal_with(&[("bitrotscan", "on"), ("max_sleep", "1s"), ("max_io", "7"), ("drive_workers", "4")]).unwrap();
    assert_eq!((c.bitrot.as_str(), c.io_count, c.drive_workers, c.sleep), ("on", 7, 4, Duration::from_secs(1)));
    assert_eq!(heal_with(&[("max_sleep", "-1s")]).unwrap().sleep, Duration::ZERO, "a negative sleep is no sleep");
    drop(_e);
    let _e = env_with(&[("S3LITE_HEAL_BITROTSCAN", "6m"), ("S3LITE_HEAL_MAX_SLEEP", "2s"), ("S3LITE_HEAL_MAX_IO", "9"), ("S3LITE_HEAL_DRIVE_WORKERS", "2")]);
    let c = heal::lookup_config(&heal::DEFAULT_KVS).unwrap();
    assert_eq!((c.bitrot.as_str(), c.io_count, c.drive_workers, c.sleep), ("6m", 9, 2, Duration::from_secs(2)));
}

#[test]
fn heal_rejects_invalid_values() {
    let _e = clean();
    for (k, v, want) in [
        ("bitrotscan", "sometimes", "'heal:bitrotscan' value invalid"),
        ("bitrotscan", "0m", "minimum bitrot cycle"),
        ("max_sleep", "x", "'heal:max_sleep' value invalid"),
        ("max_io", "x", "'heal:max_io' value invalid"),
        ("drive_workers", "x", "'heal:drive_workers' value invalid"),
        ("drive_workers", "0", "zero or negative"),
        ("bogus", "1", "invalid keys"),
    ] {
        let error = heal_with(&[(k, v)]).unwrap_err().to_string();
        assert!(error.contains(want), "{k}={v}: {error}");
    }
}

#[test]
fn heal_bitrot_cycle_parser() {
    assert_eq!(heal::parse_bitrot_config("on").unwrap(), 0);
    assert_eq!(heal::parse_bitrot_config("off").unwrap(), -1);
    assert_eq!(heal::parse_bitrot_config("2m").unwrap(), 2 * 30 * 24 * 3600 * 1_000_000_000);
    assert_eq!(heal::parse_bitrot_config("x").unwrap_err().to_string(), "unknown format");
    assert!(heal::parse_bitrot_config("xm").is_err());
    assert!(heal::parse_bitrot_config("0m").is_err());
}

#[test]
fn heal_update_caches_the_cycle() {
    let mut c = heal::Config::default();
    c.update(heal::Config { bitrot: "3m".into(), io_count: 5, sleep: Duration::from_secs(1), drive_workers: 6, ..Default::default() });
    assert_eq!(c.bitrot_scan_cycle(), 3 * 30 * 24 * 3600 * 1_000_000_000);
    assert_eq!(c.get_workers(), 6);
    assert_eq!(c.duplicate(), (5, Duration::from_secs(1), "3m".to_string()));
    c.update(heal::Config { bitrot: "garbage".into(), ..Default::default() });
    assert_eq!(c.bitrot_scan_cycle(), -1, "an invalid value disables bitrot scans");
    c.update(heal::Config { bitrot: "on".into(), ..Default::default() });
    assert_eq!(c.bitrot_scan_cycle(), 0);
    assert!(heal::HELP.lookup("bitrotscan").1);
    assert_eq!(serde_json::to_value(&c).unwrap()["bitrotscan"], "on");
}

// ---- ilm ----

#[test]
fn ilm_defaults_overrides_and_errors() {
    let _e = clean();
    let (c, r) = ilm::lookup_config(&ilm::DEFAULT_KVS);
    r.unwrap();
    assert_eq!((c.transition_workers, c.expiration_workers), (100, 100));
    let (c, r) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("transition_workers", "5"), ("expiration_workers", "6")]));
    r.unwrap();
    assert_eq!((c.transition_workers, c.expiration_workers), (5, 6));
    let (_, r) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("transition_workers", "x")]));
    assert!(r.is_err());
    let (_, r) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("expiration_workers", "x")]));
    assert!(r.is_err());
    let (c, r) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("bogus", "x")]));
    assert!(r.is_err());
    assert_eq!(c.transition_workers, 100, "the defaults come back with the error");
    // the retired access-tier keys are accepted
    let (_, r) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("access_tiering", "on"), ("access_workers", "2")]));
    r.unwrap();
    assert!(ilm::HELP.lookup("transition_workers").1);
    drop(_e);
    let _e = env_with(&[("S3LITE_ILM_TRANSITION_WORKERS", "11"), ("S3LITE_ILM_EXPIRATION_WORKERS", "12")]);
    let (c, r) = ilm::lookup_config(&ilm::DEFAULT_KVS);
    r.unwrap();
    assert_eq!((c.transition_workers, c.expiration_workers), (11, 12));
}

// ---- scanner ----

fn scanner_with(pairs: &[(&str, &str)]) -> anyhow::Result<scanner::Config> {
    scanner::lookup_config(&with(&scanner::DEFAULT_KVS, pairs))
}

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
        let c = scanner_with(&[("speed", name)]).unwrap();
        assert_eq!((c.delay, c.max_wait, c.cycle), (delay, wait, cycle), "{name}");
        assert_eq!((c.excess_versions, c.excess_folders, c.idle_mode), (100, 50000, 0));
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
    let c = scanner_with(&[("alert_excess_versions", "5"), ("alert_excess_folders", "6")]).unwrap();
    assert_eq!((c.excess_versions, c.excess_folders), (5, 6));
    assert!(scanner_with(&[("alert_excess_versions", "x")]).is_err());
    assert!(scanner_with(&[("alert_excess_folders", "x")]).is_err());
    assert!(scanner_with(&[("bogus", "1")]).is_err());
    drop(_e);
    let _e = env_with(&[("S3LITE_SCANNER_SPEED", "fast"), ("S3LITE_SCANNER_IDLE_SPEED", "off"), ("S3LITE_SCANNER_ALERT_EXCESS_VERSIONS", "9"), ("S3LITE_SCANNER_ALERT_EXCESS_FOLDERS", "8")]);
    let c = scanner::lookup_config(&scanner::DEFAULT_KVS).unwrap();
    assert_eq!((c.delay, c.idle_mode, c.excess_versions, c.excess_folders), (1.0, 1, 9, 8));
}

#[test]
fn scanner_deprecated_settings_are_validated() {
    let _e = clean();
    // deprecated delay/max_wait/cycle are read (and validated) while the speed is the default one
    scanner_with(&[("delay", "3"), ("max_wait", "2s"), ("cycle", "5m")]).unwrap();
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
