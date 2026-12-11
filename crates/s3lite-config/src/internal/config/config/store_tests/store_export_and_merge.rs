use super::*;

fn configured_export() -> SubsysInfo {
    let mut defaults = entries(&[(ENABLE, ENABLE_OFF), ("config_url", ""), ("client_id", ""), (COMMENT, "")]);
    defaults.iter_mut().find(|item| item.key == "client_id").unwrap().hidden_if_empty = true;
    SubsysInfo {
        sub_sys: IDENTITY_OPEN_ID_SUB_SYS.into(),
        target: "team".into(),
        defaults,
        config: entries(&[
            (ENABLE, ENABLE_ON),
            ("config_url", "https://id.example"),
            ("client_id", ""),
            ("retired", "legacy"),
            (COMMENT, "team login"),
        ]),
        env_map: HashMap::from([(
            COMMENT.into(),
            EnvPair { name: "S3LITE_IDENTITY_OPENID_COMMENT_team".into(), value: "cloud login".into() },
        )]),
    }
}

#[test]
fn config_export_includes_environment_comments_and_active_parameters() {
    let info = configured_export();
    let mut output = String::new();
    info.write_to(&mut output, false);
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines[0], "# S3LITE_IDENTITY_OPENID_COMMENT_team=cloud login");
    assert_eq!(lines[1], r#"identity_openid:team config_url=https://id.example comment="team login" "#);
}

#[test]
fn disabled_default_target_exports_its_settings_in_a_comment() {
    let mut info = configured_export();
    info.target = DEFAULT.into();
    info.config.set(ENABLE, ENABLE_OFF);
    info.config.set("client_id", "inventory-admin");
    info.env_map.clear();
    let mut output = String::new();
    info.write_to(&mut output, true);
    assert_eq!(
        output.lines().next().unwrap(),
        r#"# identity_openid enable=off config_url=https://id.example client_id=inventory-admin comment="team login" "#
    );
}

#[test]
fn merge_keeps_stored_settings_and_fills_missing_defaults() {
    register_defaults();
    let mut config = Config::default();
    config.0.insert(
        API_SUB_SYS.into(),
        HashMap::from([(
            DEFAULT.into(),
            entries(&[("requests_max", "12"), ("replication_workers", "10"), ("replication_failed_workers", "2")]),
        )]),
    );
    config.0.insert("filesystem".into(), HashMap::from([(DEFAULT.into(), entries(&[(ENABLE, ENABLE_ON)]))]));
    let merged = config.merge();
    let api = merged.kv(API_SUB_SYS, DEFAULT);
    assert_eq!(api.get_value("requests_max"), "12");
    assert_eq!(api.get_value("cluster_deadline"), "10s");
    assert!(!api.lookup("replication_workers").1);
    assert!(!api.lookup("replication_failed_workers").1);
    assert!(!merged.contains_key("filesystem"));
    assert_eq!(config.kv(API_SUB_SYS, DEFAULT).get_value("replication_workers"), "10");
    assert!(NOTIFY_SUB_SYSTEMS.includes(NOTIFY_WEBHOOK_SUB_SYS));
    assert!(LOGGER_SUB_SYSTEMS.includes(AUDIT_WEBHOOK_SUB_SYS));
}

#[test]
fn environment_merging_adds_default_and_named_targets_missing_on_disk() {
    let _environment = crate::pkg::env::lock_set_env();
    let _default = EnvOverride::set("S3LITE_NOTIFY_WEBHOOK_ENABLE", "on");
    let _new = EnvOverride::set("S3LITE_NOTIFY_WEBHOOK_ENABLE_receipts", "on");
    let _existing = EnvOverride::set("S3LITE_NOTIFY_WEBHOOK_ENABLE_inventory", "on");
    let stored = HashMap::from([("inventory".into(), entries(&[("endpoint", "https://inventory.example")]))]);
    let defaults = entries(&[(ENABLE, ENABLE_OFF), ("endpoint", "")]);
    let merged = merge(&stored, "S3LITE_NOTIFY_WEBHOOK_ENABLE", &defaults);
    assert_eq!(merged[DEFAULT], defaults);
    assert_eq!(merged["receipts"], defaults);
    assert_eq!(merged["inventory"].get_value("endpoint"), "https://inventory.example");
}

#[test]
fn site_lookup_prefers_site_region_and_reports_invalid_names() {
    let _environment = crate::pkg::env::lock_set_env();
    let legacy_region = entries(&[(REGION_NAME, "legacy_1"), (COMMENT, "migrated region")]);
    let mut live = lookup_site(&KVS::default(), &legacy_region).unwrap();
    assert_eq!(live.region(), "legacy_1");
    assert_eq!(live.name(), "");
    live.update(lookup_site(&entries(&[(NAME_KEY, "edge-1"), (REGION_KEY, "eu-west-1")]), &legacy_region).unwrap());
    assert_eq!(live.region(), "eu-west-1");
    assert_eq!(live.name(), "edge-1");
    assert_eq!(lookup_site(&KVS::default(), &KVS::default()).unwrap().region(), "");

    for (field, value, expected) in [
        (REGION_KEY, "1invalid", "region"),
        (NAME_KEY, "Z", "site name"),
        (NAME_KEY, "e", "site name"),
        (NAME_KEY, "edge rack", "site name"),
    ] {
        let error = lookup_site(&entries(&[(field, value)]), &KVS::default()).unwrap_err();
        assert!(error.to_string().starts_with(expected), "{error}");
    }
    let error = lookup_site(&KVS::default(), &entries(&[("old_location", "incorrect")])).unwrap_err();
    assert!(error.to_string().contains("could not load region from legacy configuration"));
    let error = lookup_site(&entries(&[("location", "incorrect")]), &KVS::default()).unwrap_err();
    assert!(error.to_string().contains("invalid keys (location)"));
}

#[test]
fn legacy_region_environment_settings_override_the_site_environment_setting() {
    let _environment = crate::pkg::env::lock_set_env();
    let legacy_region = entries(&[(REGION_NAME, "legacy_1")]);
    let _site_region = EnvOverride::set("S3LITE_SITE_REGION", "site-env-1");
    let _region_name = EnvOverride::set("S3LITE_REGION_NAME", "legacy-env-1");
    let site = lookup_site(&KVS::default(), &legacy_region).unwrap();
    assert_eq!(site.region(), "legacy-env-1");
    let _region = EnvOverride::set("S3LITE_REGION", "legacy-env-2");
    let site = lookup_site(&KVS::default(), &legacy_region).unwrap();
    assert_eq!(site.region(), "legacy-env-2");
}

#[test]
fn target_discovery_uses_the_longest_openid_setting_name() {
    let _environment = crate::pkg::env::lock_set_env();
    let _dynamic = EnvOverride::set("S3LITE_IDENTITY_OPENID_REDIRECT_URI_DYNAMIC_staff", "on");
    let _missing_target = EnvOverride::set("S3LITE_IDENTITY_OPENID_REDIRECT_URI_", "https://id.example");
    for parameters in [
        entries(&[("redirect_uri", ""), ("redirect_uri_dynamic", "off")]),
        entries(&[("redirect_uri_dynamic", "off"), ("redirect_uri", "")]),
    ] {
        let targets = super::super::keys_env::env_target_prefixes(IDENTITY_OPEN_ID_SUB_SYS, &parameters);
        assert_eq!(targets.len(), 1);
        assert_eq!(
            targets["S3LITE_IDENTITY_OPENID_REDIRECT_URI_DYNAMIC_staff"],
            "S3LITE_IDENTITY_OPENID_REDIRECT_URI_DYNAMIC_"
        );
    }
    let error = super::super::keys_env::check_unknown_env_vars(
        IDENTITY_OPEN_ID_SUB_SYS,
        &["redirect_uri".into(), "redirect_uri_dynamic".into()],
    )
    .unwrap_err();
    assert!(error.to_string().contains("S3LITE_IDENTITY_OPENID_REDIRECT_URI_"));
    assert!(!error.to_string().contains("DYNAMIC_staff"));
}

#[test]
fn startup_registers_a_deprecation_hint_for_legacy_region_configuration() {
    register_help_deprecated_sub_sys(HashMap::from([(
        REGION_SUB_SYS.into(),
        HelpKV {
            key: REGION_SUB_SYS.into(),
            description: "[DEPRECATED - use `site` instead] label the location of the server".into(),
            ..Default::default()
        },
    )]));
    let registry = HELP_DEPRECATED_SUB_SYS_MAP.read();
    assert_eq!(registry[REGION_SUB_SYS].key, REGION_SUB_SYS);
    assert!(registry[REGION_SUB_SYS].description.contains("use `site` instead"));
}

#[test]
fn merge_with_an_explicit_rename_uses_the_current_subsystem_defaults() {
    register_defaults();
    let legacy: Config = serde_json::from_value(json!({
        "compress": {"_": [{"key": "enable", "value": "on"}, {"key": "extensions", "value": ".ndjson"}]}
    }))
    .unwrap();
    let renames = HashMap::from([("compress".into(), COMPRESSION_SUB_SYS.into())]);
    let merged = legacy.merge_with(&renames, &HashMap::new());
    let settings = merged.kv(COMPRESSION_SUB_SYS, DEFAULT);
    assert_eq!(settings.get_value(ENABLE), ENABLE_ON);
    assert_eq!(settings.get_value("extensions"), ".ndjson");
    assert_eq!(settings.get_value("mime_types"), crate::internal::config::compress::DEFAULT_MIME_TYPES);
    assert!(!merged.contains_key("compress"));
}
