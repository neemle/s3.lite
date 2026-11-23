use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config;
use s3lite_config::internal::config::{KVS, compress, drive, heal, ilm, scanner};
use std::time::Duration;

pub(super) fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, value) in pairs {
        k.set(key, value);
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
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(!config.enabled && !config.allow_encrypted);
    assert!(config.extensions.is_empty() && config.mime_types.is_empty(), "lists are only read when enabled");
    // an empty KVS has no enable value: tolerated as disabled
    assert!(!compress::lookup_config(&KVS::default()).unwrap().enabled);
}

#[test]
fn compress_enabled_with_lists_from_the_kvs() {
    let _e = clean();
    let test_compress_with = compress_with(&[("enable", "on"), ("extensions", ".txt,.csv"), ("mime_types", "text/*,application/json")]).unwrap();
    assert!(test_compress_with.enabled && !test_compress_with.allow_encrypted);
    assert_eq!(test_compress_with.extensions, vec![".txt", ".csv"]);
    assert_eq!(test_compress_with.mime_types, vec!["text/*", "application/json"]);
    let test_compress_with = compress_with(&[("enable", "on"), ("allow_encryption", "on")]).unwrap();
    assert!(test_compress_with.allow_encrypted);
    assert_eq!(test_compress_with.extensions, compress::DEFAULT_EXTENSIONS.split(',').collect::<Vec<_>>());
}

#[test]
fn compress_env_names_current_and_legacy() {
    let _e = env_with(&[("S3LITE_COMPRESSION_ENABLE", "on"), ("S3LITE_COMPRESSION_ALLOW_ENCRYPTION", "on"), ("S3LITE_COMPRESSION_EXTENSIONS", ".a"), ("S3LITE_COMPRESSION_MIME_TYPES", "x/y")]);
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(config.enabled && config.allow_encrypted);
    assert_eq!((config.extensions, config.mime_types), (vec![".a".to_string()], vec!["x/y".to_string()]));
    drop(_e);
    let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), ("S3LITE_COMPRESS_ALLOW_ENCRYPTION", "on"), ("S3LITE_COMPRESS_MIME_TYPES", "m/one")]);
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(config.enabled && config.allow_encrypted);
    assert_eq!(config.mime_types, vec!["m/one"]);
    drop(_e);
    let _e = env_with(&[("S3LITE_COMPRESS", "on"), ("S3LITE_COMPRESS_MIMETYPES", "m/two")]);
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(config.enabled);
    assert_eq!(config.mime_types, vec!["m/two"]);
}

#[test]
fn compress_legacy_extensions_env_is_honoured() {
    // S3LITE_COMPRESS_EXTENSIONS used to be parsed from the wrong variable and always failed
    let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), ("S3LITE_COMPRESS_EXTENSIONS", ".legacy,.old")]);
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert_eq!(config.extensions, vec![".legacy", ".old"]);
}

#[test]
fn compress_rejects_bad_lists_and_flags() {
    let _e = clean();
    for (k, value, want) in [
        ("extensions", ",", "cannot be empty"),
        ("extensions", "/", "cannot be '/'"),
        ("mime_types", ",,", "cannot be empty"),
        ("mime_types", "/", "cannot be '/'"),
    ] {
        let error = compress_with(&[("enable", "on"), (k, value)]).unwrap_err().to_string();
        assert!(error.contains(want) && error.contains("Invalid S3LITE_COMPRESSION_"), "{k}={value}: {error}");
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
    let mut test_config = config::Config::default();
    compress::set_compression_config(&mut test_config, compress::Config::default());
    assert!(test_config.is_empty(), "disabled settings are not migrated");
    compress::set_compression_config(&mut test_config, compress::Config { enabled: true, extensions: vec![".a".into(), ".b".into()], mime_types: vec!["x/*".into()], ..Default::default() });
    let k = test_config.kv("compression", "_");
    assert_eq!((k.get_value("enable").as_str(), k.get_value("extensions").as_str(), k.get_value("mime_types").as_str()), ("on", ".a,.b", "x/*"));
    assert!(compress::HELP.lookup("extensions").1);
    let json = serde_json::to_value(compress::Config::default()).unwrap();
    assert_eq!(json["enabled"], false);
}

// ---- drive ----

#[test]
fn drive_timeouts() {
    let _e = clean();
    let config = drive::lookup_config(&drive::DEFAULT_KVS).unwrap();
    assert_eq!(config.get_max_timeout(), Duration::from_secs(30));
    let config = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", "45s")])).unwrap();
    assert_eq!(config.get_op_timeout(), Duration::from_secs(45));
    // unparsable or sub-second values fall back to 30s
    for timeout in ["x", "100ms"] {
        let config = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", timeout)])).unwrap();
        assert_eq!(config.max_timeout, Duration::from_secs(30), "{timeout}");
    }
    let config = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", "")])).unwrap();
    assert_eq!(config.max_timeout, Duration::from_secs(30));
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
    let mut config = drive::Config::default();
    config.update(drive::Config { max_timeout: Duration::from_secs(9) }).unwrap();
    assert_eq!(config.get_max_timeout(), Duration::from_secs(9));
    assert!(serde_json::to_value(&config).unwrap()["maxTimeout"].is_object());
}

// ---- heal ----

fn heal_with(pairs: &[(&str, &str)]) -> anyhow::Result<heal::Config> {
    heal::lookup_config(&with(&heal::DEFAULT_KVS, pairs))
}

#[test]
fn heal_defaults_and_values() {
    let _e = clean();
    let config = heal::lookup_config(&heal::DEFAULT_KVS).unwrap();
    assert_eq!((config.bitrot.as_str(), config.io_count, config.drive_workers), ("off", 100, -1));
    assert_eq!(config.sleep, Duration::from_millis(250));
    let config = heal_with(&[("bitrotscan", "on"), ("max_sleep", "1s"), ("max_io", "7"), ("drive_workers", "4")]).unwrap();
    assert_eq!((config.bitrot.as_str(), config.io_count, config.drive_workers, config.sleep), ("on", 7, 4, Duration::from_secs(1)));
    assert_eq!(heal_with(&[("max_sleep", "-1s")]).unwrap().sleep, Duration::ZERO, "a negative sleep is no sleep");
    drop(_e);
    let _e = env_with(&[("S3LITE_HEAL_BITROTSCAN", "6m"), ("S3LITE_HEAL_MAX_SLEEP", "2s"), ("S3LITE_HEAL_MAX_IO", "9"), ("S3LITE_HEAL_DRIVE_WORKERS", "2")]);
    let config = heal::lookup_config(&heal::DEFAULT_KVS).unwrap();
    assert_eq!((config.bitrot.as_str(), config.io_count, config.drive_workers, config.sleep), ("6m", 9, 2, Duration::from_secs(2)));
}

#[test]
fn heal_rejects_invalid_values() {
    let _e = clean();
    for (k, value, want) in [
        ("bitrotscan", "sometimes", "'heal:bitrotscan' value invalid"),
        ("bitrotscan", "0m", "minimum bitrot cycle"),
        ("max_sleep", "x", "'heal:max_sleep' value invalid"),
        ("max_io", "x", "'heal:max_io' value invalid"),
        ("drive_workers", "x", "'heal:drive_workers' value invalid"),
        ("drive_workers", "0", "zero or negative"),
        ("bogus", "1", "invalid keys"),
    ] {
        let error = heal_with(&[(k, value)]).unwrap_err().to_string();
        assert!(error.contains(want), "{k}={value}: {error}");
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
    let mut config = heal::Config::default();
    config.update(heal::Config { bitrot: "3m".into(), io_count: 5, sleep: Duration::from_secs(1), drive_workers: 6, ..Default::default() });
    assert_eq!(config.bitrot_scan_cycle(), 3 * 30 * 24 * 3600 * 1_000_000_000);
    assert_eq!(config.get_workers(), 6);
    assert_eq!(config.duplicate(), (5, Duration::from_secs(1), "3m".to_string()));
    config.update(heal::Config { bitrot: "garbage".into(), ..Default::default() });
    assert_eq!(config.bitrot_scan_cycle(), -1, "an invalid value disables bitrot scans");
    config.update(heal::Config { bitrot: "on".into(), ..Default::default() });
    assert_eq!(config.bitrot_scan_cycle(), 0);
    assert!(heal::HELP.lookup("bitrotscan").1);
    assert_eq!(serde_json::to_value(&config).unwrap()["bitrotscan"], "on");
}

// ---- ilm ----

#[test]
fn ilm_defaults_overrides_and_errors() {
    let _e = clean();
    let (config, result) = ilm::lookup_config(&ilm::DEFAULT_KVS);
    result.unwrap();
    assert_eq!((config.transition_workers, config.expiration_workers), (100, 100));
    let (config, result) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("transition_workers", "5"), ("expiration_workers", "6")]));
    result.unwrap();
    assert_eq!((config.transition_workers, config.expiration_workers), (5, 6));
    let (_, result) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("transition_workers", "x")]));
    assert!(result.is_err());
    let (_, result) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("expiration_workers", "x")]));
    assert!(result.is_err());
    let (config, result) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("bogus", "x")]));
    assert!(result.is_err());
    assert_eq!(config.transition_workers, 100, "the defaults come back with the error");
    // the retired access-tier keys are accepted
    let (_, result) = ilm::lookup_config(&with(&ilm::DEFAULT_KVS, &[("access_tiering", "on"), ("access_workers", "2")]));
    result.unwrap();
    assert!(ilm::HELP.lookup("transition_workers").1);
    drop(_e);
    let _e = env_with(&[("S3LITE_ILM_TRANSITION_WORKERS", "11"), ("S3LITE_ILM_EXPIRATION_WORKERS", "12")]);
    let (config, result) = ilm::lookup_config(&ilm::DEFAULT_KVS);
    result.unwrap();
    assert_eq!((config.transition_workers, config.expiration_workers), (11, 12));
}

// ---- scanner ----

pub(super) fn scanner_with(pairs: &[(&str, &str)]) -> anyhow::Result<scanner::Config> {
    scanner::lookup_config(&with(&scanner::DEFAULT_KVS, pairs))
}
