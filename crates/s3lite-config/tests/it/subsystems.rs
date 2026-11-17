//! `callhome`, `compress`, `drive`, `heal`, `ilm`, `scanner`, `subnet` and `server`: defaults, overrides and errors.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, callhome, compress, drive, heal, ilm, scanner, subnet, KVS};
use s3lite_time::SignedDuration;
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, v) in pairs {
        k.Set(key, v);
    }
    k
}

// ---- callhome ----

#[test]
fn callhome_defaults_and_overrides() {
    let _e = clean();
    let c = callhome::LookupConfig(&callhome::DefaultKVS).unwrap();
    assert!(!c.Enabled());
    assert_eq!(c.FrequencyDur(), Duration::from_secs(24 * 3600));
    let c = callhome::LookupConfig(&with(&callhome::DefaultKVS, &[("enable", "on"), ("frequency", "90s")])).unwrap();
    assert!(c.Enabled());
    assert_eq!(c.FrequencyDur(), Duration::from_secs(90));
    drop(_e);
    let _e = env_with(&[("S3LITE_CALLHOME_ENABLE", "on"), ("S3LITE_CALLHOME_FREQUENCY", "1h")]);
    let c = callhome::LookupConfig(&callhome::DefaultKVS).unwrap();
    assert!(c.Enabled());
    assert_eq!(c.FrequencyDur(), Duration::from_secs(3600));
}

#[test]
fn callhome_rejects_bad_input_and_updates() {
    let _e = clean();
    assert!(callhome::LookupConfig(&with(&callhome::DefaultKVS, &[("frequency", "often")])).is_err());
    assert!(callhome::LookupConfig(&with(&callhome::DefaultKVS, &[("bogus", "1")])).is_err());
    let mut c = callhome::Config::default();
    assert_eq!(c.FrequencyDur(), callhome::callhomeCycleDefault, "zero means the default cycle");
    c.Update(callhome::Config { Enable: true, Frequency: SignedDuration(-5) });
    assert!(c.Enabled());
    assert_eq!(c.FrequencyDur(), Duration::ZERO, "a negative frequency fires at once");
    assert_eq!(serde_json::to_value(&c).unwrap()["enable"], true);
    assert!(callhome::HelpCallhome.Lookup("frequency").1);
}

// ---- compress ----

fn compress_with(pairs: &[(&str, &str)]) -> anyhow::Result<compress::Config> {
    compress::LookupConfig(&with(&compress::DefaultKVS, pairs))
}

#[test]
fn compress_disabled_by_default() {
    let _e = clean();
    let c = compress::LookupConfig(&compress::DefaultKVS).unwrap();
    assert!(!c.Enabled && !c.AllowEncrypted);
    assert!(c.Extensions.is_empty() && c.MimeTypes.is_empty(), "lists are only read when enabled");
    // an empty KVS has no enable value: tolerated as disabled
    assert!(!compress::LookupConfig(&KVS::default()).unwrap().Enabled);
}

#[test]
fn compress_enabled_with_lists_from_the_kvs() {
    let _e = clean();
    let c = compress_with(&[("enable", "on"), ("extensions", ".txt,.csv"), ("mime_types", "text/*,application/json")]).unwrap();
    assert!(c.Enabled && !c.AllowEncrypted);
    assert_eq!(c.Extensions, vec![".txt", ".csv"]);
    assert_eq!(c.MimeTypes, vec!["text/*", "application/json"]);
    let c = compress_with(&[("enable", "on"), ("allow_encryption", "on")]).unwrap();
    assert!(c.AllowEncrypted);
    assert_eq!(c.Extensions, compress::DefaultExtensions.split(',').collect::<Vec<_>>());
}

#[test]
fn compress_env_names_current_and_legacy() {
    let _e = env_with(&[("S3LITE_COMPRESSION_ENABLE", "on"), ("S3LITE_COMPRESSION_ALLOW_ENCRYPTION", "on"), ("S3LITE_COMPRESSION_EXTENSIONS", ".a"), ("S3LITE_COMPRESSION_MIME_TYPES", "x/y")]);
    let c = compress::LookupConfig(&compress::DefaultKVS).unwrap();
    assert!(c.Enabled && c.AllowEncrypted);
    assert_eq!((c.Extensions, c.MimeTypes), (vec![".a".to_string()], vec!["x/y".to_string()]));
    drop(_e);
    let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), ("S3LITE_COMPRESS_ALLOW_ENCRYPTION", "on"), ("S3LITE_COMPRESS_MIME_TYPES", "m/one")]);
    let c = compress::LookupConfig(&compress::DefaultKVS).unwrap();
    assert!(c.Enabled && c.AllowEncrypted);
    assert_eq!(c.MimeTypes, vec!["m/one"]);
    drop(_e);
    let _e = env_with(&[("S3LITE_COMPRESS", "on"), ("S3LITE_COMPRESS_MIMETYPES", "m/two")]);
    let c = compress::LookupConfig(&compress::DefaultKVS).unwrap();
    assert!(c.Enabled);
    assert_eq!(c.MimeTypes, vec!["m/two"]);
}

#[test]
fn compress_legacy_extensions_env_is_honoured() {
    // S3LITE_COMPRESS_EXTENSIONS used to be parsed from the wrong variable and always failed
    let _e = env_with(&[("S3LITE_COMPRESS_ENABLE", "on"), ("S3LITE_COMPRESS_EXTENSIONS", ".legacy,.old")]);
    let c = compress::LookupConfig(&compress::DefaultKVS).unwrap();
    assert_eq!(c.Extensions, vec![".legacy", ".old"]);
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
        let err = compress_with(&[("enable", "on"), (k, v)]).unwrap_err().to_string();
        assert!(err.contains(want) && err.contains("Invalid S3LITE_COMPRESSION_"), "{k}={v}: {err}");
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
        let err = compress::LookupConfig(&compress::DefaultKVS).unwrap_err().to_string();
        assert!(err.contains(want), "{var}: {err}");
    }
}

#[test]
fn compress_include_parser_and_migration() {
    assert_eq!(compress::parseCompressIncludes("a,b").unwrap(), vec!["a", "b"]);
    assert!(compress::parseCompressIncludes("a,").is_err());
    let mut c = config::Config::default();
    compress::SetCompressionConfig(&mut c, compress::Config::default());
    assert!(c.is_empty(), "disabled settings are not migrated");
    compress::SetCompressionConfig(&mut c, compress::Config { Enabled: true, Extensions: vec![".a".into(), ".b".into()], MimeTypes: vec!["x/*".into()], ..Default::default() });
    let k = c.kv("compression", "_");
    assert_eq!((k.Get("enable").as_str(), k.Get("extensions").as_str(), k.Get("mime_types").as_str()), ("on", ".a,.b", "x/*"));
    assert!(compress::Help.Lookup("extensions").1);
    let json = serde_json::to_value(compress::Config::default()).unwrap();
    assert_eq!(json["enabled"], false);
}

// ---- drive ----

#[test]
fn drive_timeouts() {
    let _e = clean();
    let c = drive::LookupConfig(&drive::DefaultKVS).unwrap();
    assert_eq!(c.GetMaxTimeout(), Duration::from_secs(30));
    let c = drive::LookupConfig(&with(&drive::DefaultKVS, &[("max_timeout", "45s")])).unwrap();
    assert_eq!(c.GetOPTimeout(), Duration::from_secs(45));
    // unparsable or sub-second values fall back to 30s
    for v in ["x", "100ms"] {
        let c = drive::LookupConfig(&with(&drive::DefaultKVS, &[("max_timeout", v)])).unwrap();
        assert_eq!(c.MaxTimeout, Duration::from_secs(30), "{v}");
    }
    let c = drive::LookupConfig(&with(&drive::DefaultKVS, &[("max_timeout", "")])).unwrap();
    assert_eq!(c.MaxTimeout, Duration::from_secs(30));
    assert!(drive::LookupConfig(&with(&drive::DefaultKVS, &[("bogus", "1")])).is_err());
    assert!(drive::HelpDrive.Lookup("max_timeout").1);
}

#[test]
fn drive_env_names_and_get_max_timeout() {
    let _e = env_with(&[("S3LITE_DRIVE_MAX_TIMEOUT", "50s")]);
    assert_eq!(drive::LookupConfig(&drive::DefaultKVS).unwrap().MaxTimeout, Duration::from_secs(50));
    drop(_e);
    let _e = env_with(&[("_S3LITE_DRIVE_MAX_TIMEOUT", "70s")]);
    assert_eq!(drive::LookupConfig(&drive::DefaultKVS).unwrap().MaxTimeout, Duration::from_secs(70));
    assert_eq!(drive::getMaxTimeout(Duration::from_millis(500)), Duration::from_secs(70), "small values use the legacy env default");
    assert_eq!(drive::getMaxTimeout(Duration::from_secs(5)), Duration::from_secs(5));
    drop(_e);
    let _e = env_with(&[("_S3LITE_DISK_MAX_TIMEOUT", "80s")]);
    assert_eq!(drive::getMaxTimeout(Duration::ZERO), Duration::from_secs(80));
    drop(_e);
    let _e = env_with(&[("_S3LITE_DISK_MAX_TIMEOUT", "nonsense")]);
    assert_eq!(drive::getMaxTimeout(Duration::ZERO), Duration::from_secs(30));
    drop(_e);
    let _e = clean();
    assert_eq!(drive::getMaxTimeout(Duration::ZERO), Duration::from_secs(30));
    let mut c = drive::Config::default();
    c.Update(drive::Config { MaxTimeout: Duration::from_secs(9) }).unwrap();
    assert_eq!(c.GetMaxTimeout(), Duration::from_secs(9));
    assert!(serde_json::to_value(&c).unwrap()["maxTimeout"].is_object());
}

// ---- heal ----

fn heal_with(pairs: &[(&str, &str)]) -> anyhow::Result<heal::Config> {
    heal::LookupConfig(&with(&heal::DefaultKVS, pairs))
}

#[test]
fn heal_defaults_and_values() {
    let _e = clean();
    let c = heal::LookupConfig(&heal::DefaultKVS).unwrap();
    assert_eq!((c.Bitrot.as_str(), c.IOCount, c.DriveWorkers), ("off", 100, -1));
    assert_eq!(c.Sleep, Duration::from_millis(250));
    let c = heal_with(&[("bitrotscan", "on"), ("max_sleep", "1s"), ("max_io", "7"), ("drive_workers", "4")]).unwrap();
    assert_eq!((c.Bitrot.as_str(), c.IOCount, c.DriveWorkers, c.Sleep), ("on", 7, 4, Duration::from_secs(1)));
    assert_eq!(heal_with(&[("max_sleep", "-1s")]).unwrap().Sleep, Duration::ZERO, "a negative sleep is no sleep");
    drop(_e);
    let _e = env_with(&[("S3LITE_HEAL_BITROTSCAN", "6m"), ("S3LITE_HEAL_MAX_SLEEP", "2s"), ("S3LITE_HEAL_MAX_IO", "9"), ("S3LITE_HEAL_DRIVE_WORKERS", "2")]);
    let c = heal::LookupConfig(&heal::DefaultKVS).unwrap();
    assert_eq!((c.Bitrot.as_str(), c.IOCount, c.DriveWorkers, c.Sleep), ("6m", 9, 2, Duration::from_secs(2)));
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
        let err = heal_with(&[(k, v)]).unwrap_err().to_string();
        assert!(err.contains(want), "{k}={v}: {err}");
    }
}

#[test]
fn heal_bitrot_cycle_parser() {
    assert_eq!(heal::parseBitrotConfig("on").unwrap(), 0);
    assert_eq!(heal::parseBitrotConfig("off").unwrap(), -1);
    assert_eq!(heal::parseBitrotConfig("2m").unwrap(), 2 * 30 * 24 * 3600 * 1_000_000_000);
    assert_eq!(heal::parseBitrotConfig("x").unwrap_err().to_string(), "unknown format");
    assert!(heal::parseBitrotConfig("xm").is_err());
    assert!(heal::parseBitrotConfig("0m").is_err());
}

#[test]
fn heal_update_caches_the_cycle() {
    let mut c = heal::Config::default();
    c.Update(heal::Config { Bitrot: "3m".into(), IOCount: 5, Sleep: Duration::from_secs(1), DriveWorkers: 6, ..Default::default() });
    assert_eq!(c.BitrotScanCycle(), 3 * 30 * 24 * 3600 * 1_000_000_000);
    assert_eq!(c.GetWorkers(), 6);
    assert_eq!(c.Clone(), (5, Duration::from_secs(1), "3m".to_string()));
    c.Update(heal::Config { Bitrot: "garbage".into(), ..Default::default() });
    assert_eq!(c.BitrotScanCycle(), -1, "an invalid value disables bitrot scans");
    c.Update(heal::Config { Bitrot: "on".into(), ..Default::default() });
    assert_eq!(c.BitrotScanCycle(), 0);
    assert!(heal::Help.Lookup("bitrotscan").1);
    assert_eq!(serde_json::to_value(&c).unwrap()["bitrotscan"], "on");
}

// ---- ilm ----

#[test]
fn ilm_defaults_overrides_and_errors() {
    let _e = clean();
    let (c, r) = ilm::LookupConfig(&ilm::DefaultKVS);
    r.unwrap();
    assert_eq!((c.TransitionWorkers, c.ExpirationWorkers), (100, 100));
    let (c, r) = ilm::LookupConfig(&with(&ilm::DefaultKVS, &[("transition_workers", "5"), ("expiration_workers", "6")]));
    r.unwrap();
    assert_eq!((c.TransitionWorkers, c.ExpirationWorkers), (5, 6));
    let (_, r) = ilm::LookupConfig(&with(&ilm::DefaultKVS, &[("transition_workers", "x")]));
    assert!(r.is_err());
    let (_, r) = ilm::LookupConfig(&with(&ilm::DefaultKVS, &[("expiration_workers", "x")]));
    assert!(r.is_err());
    let (c, r) = ilm::LookupConfig(&with(&ilm::DefaultKVS, &[("bogus", "x")]));
    assert!(r.is_err());
    assert_eq!(c.TransitionWorkers, 100, "the defaults come back with the error");
    // the retired access-tier keys are accepted
    let (_, r) = ilm::LookupConfig(&with(&ilm::DefaultKVS, &[("access_tiering", "on"), ("access_workers", "2")]));
    r.unwrap();
    assert!(ilm::Help.Lookup("transition_workers").1);
    drop(_e);
    let _e = env_with(&[("S3LITE_ILM_TRANSITION_WORKERS", "11"), ("S3LITE_ILM_EXPIRATION_WORKERS", "12")]);
    let (c, r) = ilm::LookupConfig(&ilm::DefaultKVS);
    r.unwrap();
    assert_eq!((c.TransitionWorkers, c.ExpirationWorkers), (11, 12));
}

// ---- scanner ----

fn scanner_with(pairs: &[(&str, &str)]) -> anyhow::Result<scanner::Config> {
    scanner::LookupConfig(&with(&scanner::DefaultKVS, pairs))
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
        assert_eq!((c.Delay, c.MaxWait, c.Cycle), (delay, wait, cycle), "{name}");
        assert_eq!((c.ExcessVersions, c.ExcessFolders, c.IdleMode), (100, 50000, 0));
    }
    let err = scanner_with(&[("speed", "warp")]).unwrap_err().to_string();
    assert!(err.contains("unknown 'warp' value"), "{err}");
}

#[test]
fn scanner_idle_speed_and_excess_alerts() {
    let _e = clean();
    assert_eq!(scanner_with(&[("idle_speed", "on")]).unwrap().IdleMode, 0);
    assert_eq!(scanner_with(&[("idle_speed", "off")]).unwrap().IdleMode, 1);
    assert!(scanner_with(&[("idle_speed", "sometimes")]).unwrap_err().to_string().contains("unknown value"));
    let c = scanner_with(&[("alert_excess_versions", "5"), ("alert_excess_folders", "6")]).unwrap();
    assert_eq!((c.ExcessVersions, c.ExcessFolders), (5, 6));
    assert!(scanner_with(&[("alert_excess_versions", "x")]).is_err());
    assert!(scanner_with(&[("alert_excess_folders", "x")]).is_err());
    assert!(scanner_with(&[("bogus", "1")]).is_err());
    drop(_e);
    let _e = env_with(&[("S3LITE_SCANNER_SPEED", "fast"), ("S3LITE_SCANNER_IDLE_SPEED", "off"), ("S3LITE_SCANNER_ALERT_EXCESS_VERSIONS", "9"), ("S3LITE_SCANNER_ALERT_EXCESS_FOLDERS", "8")]);
    let c = scanner::LookupConfig(&scanner::DefaultKVS).unwrap();
    assert_eq!((c.Delay, c.IdleMode, c.ExcessVersions, c.ExcessFolders), (1.0, 1, 9, 8));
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
    scanner::lookupDeprecatedScannerConfig(&scanner_kvs_deprecated(), &mut cfg).unwrap();
    assert_eq!((cfg.Delay, cfg.MaxWait, cfg.Cycle), (4.0, Duration::from_secs(3), Duration::from_secs(60)));
    drop(_e);
    let _e = env_with(&[("S3LITE_SCANNER_DELAY", "6"), ("S3LITE_SCANNER_MAX_WAIT", "7s"), ("S3LITE_SCANNER_CYCLE", "2m")]);
    let mut cfg = scanner::Config::default();
    scanner::lookupDeprecatedScannerConfig(&scanner::DefaultKVS, &mut cfg).unwrap();
    assert_eq!((cfg.Delay, cfg.MaxWait, cfg.Cycle), (6.0, Duration::from_secs(7), Duration::from_secs(120)));
    assert!(scanner::Help.Lookup("speed").1);
}

fn scanner_kvs_deprecated() -> KVS {
    with(&scanner::DefaultKVS, &[("delay", "1"), ("max_wait", "1s")])
}

// ---- subnet ----

#[test]
fn subnet_is_disabled_but_parses_its_keys() {
    let _e = clean();
    let c = subnet::LookupConfig(&with(&subnet::DefaultKVS, &[("license", "  lic "), ("api_key", " key "), ("proxy", "http://proxy:3128")]), None).unwrap();
    assert_eq!((c.License.as_str(), c.APIKey.as_str(), c.Proxy.as_str()), ("lic", "key", "http://proxy:3128"));
    assert!(!c.Registered());
    assert!(c.Upload("http://x", "f", b"data").unwrap_err().to_string().contains("disabled"));
    assert!(c.Post("http://x", &serde_json::json!({})).unwrap_err().to_string().contains("disabled"));
    assert_eq!(subnet::errSubnetDisabled().to_string(), "s3.lite SUBNET integration is disabled in s3.lite");
    assert_eq!(subnet::LoggerWebhookName, "subnet");
    assert!(subnet::HelpSubnet.Lookup("license").1);
}

#[test]
fn subnet_rejects_bad_keys_and_proxy() {
    let _e = clean();
    assert!(subnet::LookupConfig(&with(&subnet::DefaultKVS, &[("bogus", "1")]), None).is_err());
    assert!(subnet::LookupConfig(&with(&subnet::DefaultKVS, &[("proxy", "not a url")]), None).is_err());
    drop(_e);
    let _e = env_with(&[("S3LITE_SUBNET_API_KEY", "envkey"), ("S3LITE_SUBNET_LICENSE", "envlic"), ("S3LITE_SUBNET_PROXY", "http://envproxy:80")]);
    let c = subnet::LookupConfig(&subnet::DefaultKVS, None).unwrap();
    assert_eq!((c.APIKey.as_str(), c.License.as_str(), c.Proxy.as_str()), ("envkey", "envlic", "http://envproxy:80"));
}

#[test]
fn subnet_transport_is_built_when_given() {
    let _e = clean();
    let client = reqwest::Client::new();
    subnet::LookupConfig(&subnet::DefaultKVS, Some(client.clone())).unwrap();
    let c = subnet::LookupConfig(&with(&subnet::DefaultKVS, &[("proxy", "http://proxy:3128")]), Some(client)).unwrap();
    assert_eq!(c.Proxy, "http://proxy:3128");
}

#[test]
fn subnet_update_and_apply_env_clear_console_variables() {
    let _e = clean();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("CONSOLE_SUBNET_LICENSE", "x") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("CONSOLE_SUBNET_API_KEY", "x") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("CONSOLE_SUBNET_PROXY", "x") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("CONSOLE_SUBNET_URL", "x") };
    let mut c = subnet::Config::default();
    let mut n = subnet::Config::default();
    (n.License, n.APIKey, n.Proxy) = ("l".into(), "k".into(), "p".into());
    c.Update(n, false);
    assert_eq!((c.License.as_str(), c.APIKey.as_str(), c.Proxy.as_str(), c.BaseURL.as_str()), ("l", "k", "p", ""));
    c.ApplyEnv();
    for v in ["CONSOLE_SUBNET_LICENSE", "CONSOLE_SUBNET_API_KEY", "CONSOLE_SUBNET_PROXY", "CONSOLE_SUBNET_URL"] {
        assert!(std::env::var_os(v).is_none(), "{v}");
    }
    let json = serde_json::to_value(&c).unwrap();
    assert_eq!(json["apiKey"], "k");
}

// ---- server ----

#[test]
fn server_config_file_forms() {
    let json = r#"{"version":"v1","rootUser":"u","rootPassword":"p","address":":9000","console-address":":9001","certs-dir":"/c",
        "options":{"ftp":{"address":":8021","passive-port-range":"30000-40000"},"sftp":{"address":":8022","ssh-private-key":"/k"}},
        "pools":[["http://h{1...4}/d"]]}"#;
    let v1: config::ServerConfigV1 = serde_json::from_str(json).unwrap();
    assert_eq!(v1.ServerConfigVersion.Version, "v1");
    assert_eq!(v1.ServerConfigCommon.Addr, ":9000");
    assert_eq!(v1.ServerConfigCommon.Options.SFTP.SSHPrivateKey, "/k");
    assert_eq!(v1.Pools, vec![vec!["http://h{1...4}/d".to_string()]]);
    let v2: config::ServerConfig = serde_json::from_str(r#"{"version":"v2","pools":[{"args":["/d{1...4}"],"set-drive-count":4}]}"#).unwrap();
    assert_eq!((v2.Pools[0].Args.clone(), v2.Pools[0].SetDriveCount), (vec!["/d{1...4}".to_string()], 4));
    let back = serde_json::to_value(&v1).unwrap();
    assert_eq!(back["rootUser"], "u", "flattened sections serialize at the top level");
    assert_eq!(back["options"]["ftp"]["passive-port-range"], "30000-40000");
    let empty: config::ServerConfig = serde_json::from_str("{}").unwrap();
    assert!(empty.Pools.is_empty());
    let _ = kvs(&[]);
}
