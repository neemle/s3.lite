use std::time::Duration;

use super::*;
use crate::fixtures::EnvOverride;
use crate::pkg::env::lock_set_env;

fn values(pairs: &[(&str, &str)]) -> KVS {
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

#[test]
fn api_config_loads_replication_and_cleanup_settings_together() {
    let _environment = lock_set_env();
    let settings = values(&[
        ("replication_priority", "fast"),
        ("replication_max_workers", "37"),
        ("replication_max_lrg_workers", "6"),
        ("transition_workers", "15"),
        ("stale_uploads_cleanup_interval", "4h"),
        ("stale_uploads_expiry", "18h"),
        ("delete_cleanup_interval", "4m"),
        ("replication_workers", "10"),
    ]);
    let config = api::lookup_config(&settings).unwrap();
    assert_eq!(config.replication_priority, "fast");
    assert_eq!(config.replication_max_workers, 37);
    assert_eq!(config.replication_max_l_workers, 6);
    assert_eq!(config.transition_workers, 15);
    assert_eq!(config.stale_uploads_cleanup_interval.to_std(), Duration::from_secs(4 * 3600));
    assert_eq!(config.stale_uploads_expiry.to_std(), Duration::from_secs(18 * 3600));
    assert_eq!(config.delete_cleanup_interval.to_std(), Duration::from_secs(4 * 60));

    let default = api::lookup_config(&KVS::default()).unwrap();
    assert_eq!(default.cors_allow_origin, ["*"]);
    assert_eq!(default.object_max_versions, i64::MAX);
    assert_eq!(default.delete_cleanup_interval.to_std(), Duration::from_secs(5 * 60));
}

#[test]
fn api_config_rejects_invalid_limits_and_cleanup_values() {
    let _environment = lock_set_env();
    for (key, value, diagnostic) in [
        ("requests_max", "-1", "invalid API max requests value"),
        ("requests_max", "none", "invalid digit"),
        ("cors_allow_origin", "https://console.example.org,", "invalid cors value"),
        ("cluster_deadline", "later", "later"),
        ("remote_transport_deadline", "later", "later"),
        ("list_quorum", "majority", "majority for list_quorum"),
        ("replication_priority", "immediate", "immediate for replication_priority"),
        ("replication_max_workers", "0", "between 1 and 500"),
        ("replication_max_workers", "501", "between 1 and 500"),
        ("replication_max_lrg_workers", "0", "between 1 and 10"),
        ("replication_max_lrg_workers", "11", "between 1 and 10"),
        ("transition_workers", "auto", "invalid digit"),
        ("delete_cleanup_interval", "later", "later"),
        ("stale_uploads_cleanup_interval", "later", "later"),
        ("stale_uploads_expiry", "later", "later"),
        ("object_max_versions", "0", "invalid object max versions value: 0"),
        ("object_max_versions", "never", "invalid digit"),
    ] {
        let error = api::lookup_config(&values(&[(key, value)])).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{key}: {error}");
    }
}

#[test]
fn help_names_operator_settings_and_the_defaults_shown_to_admin_clients() {
    for (help, key, text) in [
        (&*api::HELP, "cluster_deadline", "(default: '10s')"),
        (&*batch::HELP, "replication_workers_wait", "(default: '0ms')"),
        (&*compress::HELP, "mime_types", "text/*"),
        (&*drive::HELP_DRIVE, "max_timeout", "30 seconds"),
        (&*heal::HELP, "max_sleep", "(default: '250ms')"),
        (&*ilm::HELP, "transition_workers", "(default: '100')"),
        (&*scanner::HELP, "alert_excess_folders", "(default: '50000')"),
        (&*storageclass::HELP, "rrs", "(default: 'EC:1')"),
    ] {
        let (entry, found) = help.lookup(key);
        assert!(found && entry.optional, "{key}");
        assert!(entry.description.contains(text), "{key}: {}", entry.description);
    }
}

#[test]
fn storage_class_parity_is_selected_by_drive_count_and_object_class() {
    let mut running = storageclass::Config::default();
    assert_eq!(running.get_parity_for_sc(storageclass::STANDARD), -1);
    assert!(running.availability_optimized());
    assert_eq!(running.inline_block(), 128 * 1024);
    assert!(running.should_inline(128 * 1024, false));
    assert!(!running.should_inline(-1, false));

    for (drives, standard, reduced) in
        [(1, 0, 0), (2, 1, 1), (3, 1, 1), (4, 2, 1), (5, 2, 1), (6, 3, 1), (7, 3, 1), (8, 4, 1)]
    {
        let config = storageclass::lookup_config(&KVS::default(), drives).unwrap();
        assert_eq!(config.get_parity_for_sc(""), standard, "{drives} drives");
        assert_eq!(config.get_parity_for_sc(storageclass::RRS), reduced, "{drives} drives");
    }
    let settings =
        values(&[("standard", "EC:3"), ("rrs", "EC:2"), ("optimize", "capacity"), ("inline_block", "80 KiB")]);
    assert!(storageclass::enabled(&settings));
    assert!(storageclass::enabled(&values(&[("rrs", "EC:1")])));
    assert!(!storageclass::enabled(&KVS::default()));
    running.update(storageclass::lookup_config(&settings, 8).unwrap());
    assert!(!running.availability_optimized());
    assert_eq!(running.get_parity_for_sc(storageclass::STANDARD), 3);
    assert_eq!(running.get_parity_for_sc(storageclass::RRS), 2);
    assert!(running.should_inline(10 * 1024, true));
    assert!(!running.should_inline(10 * 1024 + 1, true));
    assert!(running.should_inline(80 * 1024, false));
    assert!(!running.should_inline(80 * 1024 + 1, false));
}

#[test]
fn storage_class_rejects_invalid_syntax_and_unusable_parity() {
    assert!(storageclass::is_valid(storageclass::STANDARD));
    assert!(storageclass::is_valid(storageclass::RRS));
    assert!(!storageclass::is_valid("STANDARD_IA"));
    for (text, diagnostic) in [
        ("EC:2:1", "Too many sections"),
        ("EC", "Too few sections"),
        ("RAID:2", "Unsupported scheme RAID"),
        ("EC:auto", "invalid digit"),
        ("EC:-1", "Unsupported parity value -1"),
    ] {
        let error = storageclass::parse_storage_class(text).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
    storageclass::validate_parity(4, 8).unwrap();
    assert!(storageclass::validate_parity(5, 8).unwrap_err().to_string().contains("less than or equal to 4"));
    for (standard, reduced, diagnostic) in [
        (5, 2, "Standard storage class parity 5"),
        (4, 5, "Reduced redundancy storage class parity 5"),
        (1, 2, "should be greater than or equal to Reduced redundancy"),
    ] {
        let error = storageclass::validate_both_parities(standard, reduced, 8).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
    assert!(storageclass::lookup_config(&values(&[("inline_block", "large")]), 8).is_err());
}

#[test]
fn legacy_storage_class_config_round_trips_parity_text() {
    let mut config = Config::default();
    storageclass::set_storage_class(&mut config, &storageclass::Config::default());
    assert!(config.kv(STORAGE_CLASS_SUB_SYS, DEFAULT).empty());

    let saved: storageclass::Config = serde_json::from_str(r#"{"standard":"EC:2","rrs":""}"#).unwrap();
    assert_eq!(saved.standard.parity, 2);
    assert_eq!(saved.rrs.parity, 0);
    assert_eq!(serde_json::to_value(saved.standard).unwrap(), "EC:2");
    assert_eq!(serde_json::to_value(saved.rrs).unwrap(), "");
    assert!(serde_json::from_str::<storageclass::StorageClass>(r#""RAID:2""#).is_err());
    storageclass::set_storage_class(&mut config, &saved);
    assert_eq!(config.kv(STORAGE_CLASS_SUB_SYS, DEFAULT).get_value("standard"), "EC:2");
    assert_eq!(config.kv(STORAGE_CLASS_SUB_SYS, DEFAULT).get_value("rrs"), "");
}

#[test]
fn drive_timeout_follows_the_current_then_legacy_environment_variables() {
    let _environment = lock_set_env();
    let _disk = EnvOverride::set("_S3LITE_DISK_MAX_TIMEOUT", "6s");
    assert_eq!(drive::get_max_timeout(Duration::ZERO), Duration::from_secs(6));
    {
        let _drive = EnvOverride::set("_S3LITE_DRIVE_MAX_TIMEOUT", "3s");
        assert_eq!(drive::get_max_timeout(Duration::ZERO), Duration::from_secs(3));
        let _current = EnvOverride::set("S3LITE_DRIVE_MAX_TIMEOUT", "18s");
        let config = drive::lookup_config(&KVS::default()).unwrap();
        assert_eq!(config.get_max_timeout(), Duration::from_secs(18));
    }
    {
        let _drive = EnvOverride::set("_S3LITE_DRIVE_MAX_TIMEOUT", "999ms");
        assert_eq!(drive::get_max_timeout(Duration::ZERO), Duration::from_secs(30));
    }
    let _current = EnvOverride::set("S3LITE_DRIVE_MAX_TIMEOUT", "  ");
    let config = drive::lookup_config(&KVS::default()).unwrap();
    assert_eq!(config.max_timeout, Duration::from_secs(30));
}

#[test]
fn legacy_scanner_environment_values_override_stored_deprecated_timings() {
    let _environment = lock_set_env();
    let _delay = EnvOverride::set("S3LITE_CRAWLER_DELAY", "13");
    let _wait = EnvOverride::set("S3LITE_CRAWLER_MAX_WAIT", "-1ms");
    let settings = values(&[("delay", "2"), ("max_wait", "1s"), ("cycle", "3m"), ("idle_speed", "off")]);
    let mut legacy = scanner::Config::default();
    scanner::lookup_deprecated_scanner_config(&settings, &mut legacy).unwrap();
    assert_eq!((legacy.delay, legacy.max_wait, legacy.cycle), (13.0, Duration::ZERO, Duration::from_secs(180)));
    assert_eq!(scanner::lookup_config(&settings).unwrap().idle_mode, 1);
}

#[test]
fn compression_reads_current_and_legacy_switches() {
    let _environment = lock_set_env();
    let _legacy_enable = EnvOverride::set("S3LITE_COMPRESS_ENABLE", "on");
    let _legacy_mimetypes = EnvOverride::set("S3LITE_COMPRESS_MIMETYPES", "application/xml");
    let _legacy_mime_types = EnvOverride::set("S3LITE_COMPRESS_MIME_TYPES", "application/csv");
    let _allow = EnvOverride::set("S3LITE_COMPRESSION_ALLOW_ENCRYPTION", "on");
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(config.enabled && config.allow_encrypted);
    assert_eq!(config.mime_types, ["application/csv"]);

    let _enable = EnvOverride::set("S3LITE_COMPRESSION_ENABLE", "off");
    let config = compress::lookup_config(&compress::DEFAULT_KVS).unwrap();
    assert!(!config.enabled);
    assert!(config.mime_types.is_empty());
}

#[test]
fn api_current_environment_switches_take_precedence_over_legacy_settings() {
    let _environment = lock_set_env();
    let _cleanup = EnvOverride::set("S3LITE_DELETE_CLEANUP_INTERVAL", "3m");
    let _legacy_versions = EnvOverride::set("_S3LITE_OBJECT_MAX_VERSIONS", "123");
    let legacy = api::lookup_config(&KVS::default()).unwrap();
    assert_eq!(legacy.delete_cleanup_interval.to_std(), Duration::from_secs(180));
    assert_eq!(legacy.object_max_versions, 123);

    let _current_limit = EnvOverride::set("S3LITE_API_OBJECT_MAX_VERSIONS", "375");
    let _direct_io = EnvOverride::set("S3LITE_API_ODIRECT", "on");
    let loaded = api::lookup_config(&values(&[("disable_odirect", "on")])).unwrap();
    assert_eq!(loaded.object_max_versions, 375);
    assert!(loaded.enable_o_direct);
}

#[test]
fn large_inline_limits_reach_the_installed_warning_sink() {
    type LogRecords = std::sync::Mutex<Vec<(String, String)>>;
    static RECORDS: LogRecords = LogRecords::new(Vec::new());
    storageclass::config_log_once_if(anyhow::anyhow!("startup before the logging hook"), "startup");
    assert!(storageclass::set_log_once_hook(|error, id| {
        RECORDS.lock().unwrap().push((id.to_owned(), error.to_string()));
    }));
    assert!(!storageclass::set_log_once_hook(|_, _| panic!("the replacement hook was installed")));
    let config =
        storageclass::lookup_config(&values(&[("inline_block", "256 KiB"), ("optimize", "availability")]), 8).unwrap();
    assert!(config.availability_optimized());
    assert_eq!(config.inline_block(), 256 * 1024);
    let records = RECORDS.lock().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].0, "256 KiB");
    assert!(records[0].1.contains("bigger than recommended max of 128KiB"));
}

#[test]
fn subsystem_lookups_reject_keys_from_the_wrong_subsystem() {
    let wrong = values(&[("remote_transport_deadline", "5s")]);
    let cases = [
        (BATCH_SUB_SYS, batch::lookup_config(&wrong).unwrap_err()),
        (COMPRESSION_SUB_SYS, compress::lookup_config(&wrong).unwrap_err()),
        (DRIVE_SUB_SYS, drive::lookup_config(&wrong).unwrap_err()),
        (HEAL_SUB_SYS, heal::lookup_config(&wrong).unwrap_err()),
        (SCANNER_SUB_SYS, scanner::lookup_config(&wrong).unwrap_err()),
        (STORAGE_CLASS_SUB_SYS, storageclass::lookup_config(&wrong, 8).unwrap_err()),
        (API_SUB_SYS, api::lookup_config(&values(&[("max_timeout", "5s")])).unwrap_err()),
    ];
    for (subsystem, error) in cases {
        assert!(error.to_string().contains(&format!("for '{subsystem}' sub-system")), "{error}");
    }
}

#[test]
fn api_pipeline_propagates_invalid_worker_count_text() {
    let _environment = lock_set_env();
    for key in ["replication_max_workers", "replication_max_lrg_workers"] {
        let error = api::lookup_config(&values(&[(key, "auto")])).unwrap_err();
        assert!(error.to_string().contains("invalid digit"), "{key}: {error}");
    }
}

#[test]
fn storage_class_lookup_propagates_invalid_parities_and_accepts_zero_rrs() {
    for key in ["standard", "rrs"] {
        let error = storageclass::lookup_config(&values(&[(key, "EC:five")]), 8).unwrap_err();
        assert!(error.to_string().contains("invalid digit"), "{key}: {error}");
    }
    let error = storageclass::lookup_config(&values(&[("standard", "EC:5")]), 8).unwrap_err();
    assert!(error.to_string().contains("Standard storage class parity 5"));
    let standard = storageclass::lookup_config(&values(&[("rrs", "EC:0")]), 8).unwrap();
    assert_eq!(standard.get_parity_for_sc(storageclass::RRS), 0);

    let mut reduced_only = storageclass::Config::default();
    reduced_only.rrs.parity = 1;
    let mut config = Config::default();
    storageclass::set_storage_class(&mut config, &reduced_only);
    assert_eq!(config.kv(STORAGE_CLASS_SUB_SYS, DEFAULT).get_value("rrs"), "EC:1");
}
