use super::*;

pub(super) fn values(pairs: &[(&str, &str)]) -> KVS {
    KVS(pairs.iter().map(|&(key, value)| KV { key: key.into(), value: value.into(), ..Default::default() }).collect())
}

#[test]
fn batch_waits_apply_each_job_setting_and_default_to_zero() {
    let mut running = batch::lookup_config(&KVS::default()).unwrap();
    assert_eq!(
        (running.replication_wait(), running.key_rotation_wait(), running.expiration_wait()),
        (Duration::ZERO, Duration::ZERO, Duration::ZERO)
    );
    let updated = batch::lookup_config(&values(&[
        ("replication_workers_wait", "25ms"),
        ("keyrotation_workers_wait", "1s"),
        ("expiration_workers_wait", "2s"),
    ]))
    .unwrap();
    running.update(updated.duplicate());
    assert_eq!(running.replication_wait(), Duration::from_millis(25));
    assert_eq!(running.key_rotation_wait(), Duration::from_secs(1));
    assert_eq!(running.expiration_wait(), Duration::from_secs(2));
}

#[test]
fn each_batch_wait_rejects_negative_and_malformed_durations() {
    for (key, job) in [
        ("replication_workers_wait", "replication"),
        ("keyrotation_workers_wait", "key rotation"),
        ("expiration_workers_wait", "expiration"),
    ] {
        let error = batch::lookup_config(&values(&[(key, "-1ms")])).unwrap_err();
        assert_eq!(error.to_string(), format!("Invalid value for batch {job} workers wait"));
        let error = batch::lookup_config(&values(&[(key, "tomorrow")])).unwrap_err();
        assert!(error.to_string().contains("tomorrow"), "{error}");
    }
}

#[test]
fn drive_timeout_falls_back_for_missing_or_unusable_settings() {
    let _environment = lock_set_env();
    for timeout in ["", "500ms", "never"] {
        let config = drive::lookup_config(&values(&[("max_timeout", timeout)])).unwrap();
        assert_eq!(config.get_max_timeout(), Duration::from_secs(30), "{timeout:?}");
    }
    let mut running = drive::lookup_config(&values(&[("max_timeout", "8s")])).unwrap();
    assert_eq!(running.get_op_timeout(), Duration::from_secs(8));
    running.update(drive::Config { max_timeout: Duration::from_millis(200) });
    assert_eq!(running.max_timeout, Duration::from_secs(30));
}

#[test]
fn ilm_reads_worker_counts_and_still_accepts_retired_access_tiering_keys() {
    let (worker_config, result) = ilm::lookup_config(&values(&[
        ("transition_workers", "5"),
        ("expiration_workers", "20"),
        ("access_tiering", "on"),
    ]));
    result.unwrap();
    assert_eq!((worker_config.transition_workers, worker_config.expiration_workers), (5, 20));

    for key in ["transition_workers", "expiration_workers", "unknown_workers"] {
        let (fallback, result) = ilm::lookup_config(&values(&[(key, "auto")]));
        assert!(result.is_err(), "{key}");
        assert_eq!((fallback.transition_workers, fallback.expiration_workers), (100, 100));
    }
}

#[test]
fn heal_updates_the_cached_scan_cycle_and_worker_settings() {
    let mut running = heal::lookup_config(&KVS::default()).unwrap();
    assert_eq!(running.get_workers(), -1);
    assert_eq!(running.duplicate(), (100, Duration::from_millis(250), "off".into()));

    let update = heal::lookup_config(&values(&[
        ("bitrotscan", "1m"),
        ("max_sleep", "-1ms"),
        ("max_io", "50"),
        ("drive_workers", "2"),
    ]))
    .unwrap();
    running.update(update);
    assert_eq!(running.bitrot_scan_cycle(), Duration::from_secs(30 * 24 * 60 * 60).as_nanos() as i64);
    assert_eq!(running.get_workers(), 2);
    assert_eq!(running.duplicate(), (50, Duration::ZERO, "1m".into()));
    assert_eq!(heal::parse_bitrot_config("on").unwrap(), 0);
    assert_eq!(heal::parse_bitrot_config("off").unwrap(), -1);
}

#[test]
fn invalid_heal_values_identify_the_parameter_that_needs_correction() {
    for (key, value, expected) in [
        ("bitrotscan", "auto", "unknown format"),
        ("bitrotscan", "0m", "minimum bitrot cycle"),
        ("bitrotscan", "jm", "invalid digit"),
        ("max_sleep", "forever", "forever"),
        ("max_io", "unlimited", "invalid digit"),
        ("drive_workers", "auto", "invalid digit"),
        ("drive_workers", "0", "zero or negative integer unsupported"),
    ] {
        let error = heal::lookup_config(&values(&[(key, value)])).unwrap_err().to_string();
        assert!(error.starts_with(&format!("'heal:{key}' value invalid:")) && error.contains(expected), "{error}");
    }
}

#[test]
fn scanner_speed_presets_control_delay_wait_and_cycle() {
    let _environment = lock_set_env();
    for (name, delay, wait_ms, cycle_secs) in [
        ("fastest", 0.0, 0, 1),
        ("fast", 1.0, 100, 60),
        ("default", 2.0, 1_000, 60),
        ("slow", 10.0, 15_000, 60),
        ("slowest", 100.0, 15_000, 1_800),
    ] {
        let config = scanner::lookup_config(&values(&[("speed", name)])).unwrap();
        assert_eq!(config.delay, delay, "{name}");
        assert_eq!(config.max_wait, Duration::from_millis(wait_ms), "{name}");
        assert_eq!(config.cycle, Duration::from_secs(cycle_secs), "{name}");
        assert_eq!(config.excess_folders, 50_000);
        assert_eq!(config.idle_mode, 0);
    }
}

#[test]
fn scanner_rejects_unknown_presets_and_invalid_alert_thresholds() {
    let _environment = lock_set_env();
    for (key, value, diagnostic) in [
        ("speed", "turbo", "unknown 'turbo' value"),
        ("idle_speed", "auto", "unknown value: 'auto'"),
        ("alert_excess_versions", "lots", "invalid digit"),
        ("alert_excess_folders", "all", "invalid digit"),
    ] {
        let error = scanner::lookup_config(&values(&[(key, value)])).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
}

#[test]
fn default_scanner_preset_validates_legacy_timing_before_using_preset_timings() {
    let _environment = lock_set_env();
    let timing = values(&[("delay", "7"), ("max_wait", "3s"), ("cycle", "2m")]);
    let config = scanner::lookup_config(&timing).unwrap();
    assert_eq!(config.delay, 2.0);
    assert_eq!(config.max_wait, Duration::from_secs(1));
    assert_eq!(config.cycle, Duration::from_secs(60));

    let mut malformed = timing.duplicate();
    for (key, value) in [("delay", "slow"), ("max_wait", "later"), ("cycle", "often")] {
        malformed.set(key, value);
        assert!(scanner::lookup_config(&malformed).is_err(), "{key}");
        malformed.set(key, &timing.get_value(key));
    }
    malformed.delete("cycle");
    let mut legacy = scanner::Config::default();
    scanner::lookup_deprecated_scanner_config(&malformed, &mut legacy).unwrap();
    assert_eq!(legacy.delay, 7.0);
    assert_eq!(legacy.max_wait, Duration::from_secs(3));
    assert_eq!(legacy.cycle, Duration::from_secs(60));

    let partial = scanner::lookup_config(&values(&[("delay", "slow")])).unwrap();
    assert_eq!(partial.max_wait, Duration::from_secs(1));
}

#[test]
fn configured_compression_selects_extensions_and_mime_types_when_enabled() {
    let _environment = lock_set_env();
    assert!(!compress::lookup_config(&KVS::default()).unwrap().enabled);
    assert!(!compress::lookup_config(&compress::DEFAULT_KVS).unwrap().enabled);

    let mut settings = values(&[
        (ENABLE, ENABLE_ON),
        ("allow_encryption", ENABLE_ON),
        ("extensions", ".log,.json"),
        ("mime_types", "text/*,application/json"),
    ]);
    let config = compress::lookup_config(&settings).unwrap();
    assert!(config.enabled && config.allow_encrypted);
    assert_eq!(config.extensions, [".log", ".json"]);
    assert_eq!(config.mime_types, ["text/*", "application/json"]);

    settings.delete("extensions");
    settings.delete("mime_types");
    let config = compress::lookup_config(&settings).unwrap();
    assert!(config.extensions.is_empty() && config.mime_types.is_empty());
}

#[test]
fn invalid_compression_values_report_the_rejected_list_or_flag() {
    let _environment = lock_set_env();
    for (key, value, diagnostic) in [
        ("extensions", ".log,", "extension/mime-type cannot be empty"),
        ("mime_types", "/", "extension/mime-type cannot be '/'"),
        ("allow_encryption", "auto", "invalid syntax"),
        (ENABLE, "auto", "invalid syntax"),
    ] {
        let mut settings = values(&[(ENABLE, ENABLE_ON), ("allow_encryption", ENABLE_OFF)]);
        settings.set(key, value);
        let error = compress::lookup_config(&settings).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{key}: {error}");
    }
}

#[test]
fn legacy_compression_migrates_enabled_selections() {
    let mut stored = Config::default();
    compress::set_compression_config(&mut stored, compress::Config::default());
    assert!(stored.sub(COMPRESSION_SUB_SYS).is_empty());
    compress::set_compression_config(
        &mut stored,
        compress::Config {
            enabled: true,
            extensions: vec![".log".into(), ".csv".into()],
            mime_types: vec!["text/*".into()],
            ..Default::default()
        },
    );
    let settings = stored.kv(COMPRESSION_SUB_SYS, DEFAULT);
    assert_eq!(settings.get_value(ENABLE), "on");
    assert_eq!(settings.get_value("extensions"), ".log,.csv");
    assert_eq!(settings.get_value("mime_types"), "text/*");
}

#[test]
fn api_config_loads_request_limits_and_processing_flags() {
    let _environment = lock_set_env();
    let settings = values(&[
        ("requests_max", "23"),
        ("cluster_deadline", "45s"),
        ("cors_allow_origin", "https://console.example.org,https://admin.example.org"),
        ("remote_transport_deadline", "35m"),
        ("list_quorum", "reduced"),
        ("disable_odirect", "on"),
        ("gzip_objects", "on"),
        ("root_access", "on"),
        ("sync_events", "on"),
        ("object_max_versions", "200"),
    ]);
    let config = api::lookup_config(&settings).unwrap();
    assert_eq!(config.requests_max, 23);
    assert_eq!(config.cluster_deadline.to_std(), Duration::from_secs(45));
    assert_eq!(config.cors_allow_origin, ["https://console.example.org", "https://admin.example.org"]);
    assert_eq!(config.remote_transport_deadline.to_std(), Duration::from_secs(35 * 60));
    assert_eq!(config.list_quorum, "reduced");
    assert!(!config.enable_o_direct);
    assert!(config.gzip_objects && config.root_access && config.sync_events);
    assert_eq!(config.object_max_versions, 200);
}
