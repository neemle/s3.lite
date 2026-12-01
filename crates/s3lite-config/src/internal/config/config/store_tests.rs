use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::Once;

use serde_json::json;

use super::*;
use crate::fixtures::EnvOverride;
use crate::internal::config::{HelpKV, HelpKVS, api, scanner};

fn entries(pairs: &[(&str, &str)]) -> KVS {
    KVS(pairs.iter().map(|&(key, value)| KV { key: key.into(), value: value.into(), ..Default::default() }).collect())
}

fn register_defaults() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        register_default_kvs(HashMap::from([
            (API_SUB_SYS.to_owned(), api::DEFAULT_KVS.clone()),
            (SCANNER_SUB_SYS.to_owned(), scanner::DEFAULT_KVS.clone()),
            (SITE_SUB_SYS.to_owned(), DEFAULT_SITE_KVS.clone()),
            (COMPRESSION_SUB_SYS.to_owned(), crate::internal::config::compress::DEFAULT_KVS.clone()),
            (
                IDENTITY_OPEN_ID_SUB_SYS.to_owned(),
                entries(&[(ENABLE, ENABLE_OFF), ("config_url", ""), ("client_secret", "")]),
            ),
        ]));
        let help = HelpKVS(vec![
            HelpKV { key: "config_url".into(), sensitive: true, ..Default::default() },
            HelpKV { key: "client_secret".into(), sensitive: true, secret: true, ..Default::default() },
            HelpKV { key: "display_name".into(), optional: true, ..Default::default() },
        ]);
        register_help_sub_sys(HashMap::from([(IDENTITY_OPEN_ID_SUB_SYS.to_owned(), help)]));
    });
}

#[test]
fn ordered_settings_distinguish_an_empty_value_from_an_absent_key() {
    let mut kvs = entries(&[("name", "edge rack"), ("region", "")]);
    let defaults = entries(&[("region", "eu-central-1")]);
    assert_eq!(kvs.key_list(), ["name", "region", "comment"]);
    assert_eq!(kvs.lookup("region"), (String::new(), true));
    assert_eq!(kvs.get_with_default("region", &defaults), "eu-central-1");
    assert_eq!(kvs.get_with_default("name", &defaults), "edge rack");
    assert_eq!(kvs.lookup_kv("name").0.to_string(), "name=\"edge rack\"");
    assert_eq!(kvs.to_string(), "name=\"edge rack\" region= ");

    let snapshot = kvs.duplicate();
    kvs.set("region", "eu-west-1");
    kvs.set(COMMENT, "serving west");
    kvs.delete("name");
    kvs.delete("obsolete");
    assert_eq!(kvs.key_list(), ["region", "comment"]);
    assert!(!kvs.lookup_kv("name").1);
    assert_eq!(snapshot.get_value("name"), "edge rack");
    assert_eq!(kvs.to_string(), "region=eu-west-1 comment=\"serving west\" ");
}

#[test]
fn saved_settings_accept_null_and_encode_ordered_nonempty_entries() {
    let file = json!({
        "api": {"_": null},
        "site": {"_": [{"key": "region", "value": "eu-west-1"}, {"key": "name", "value": "edge"}]}
    });
    let config: Config = serde_json::from_value(file.clone()).unwrap();
    assert!(config.kv(API_SUB_SYS, DEFAULT).empty());
    assert_eq!(config.kv(SITE_SUB_SYS, DEFAULT).key_list(), ["region", "name", "comment"]);
    assert!(config.kv(SITE_SUB_SYS, "missing").empty());
    assert!(config.sub("unknown").is_empty());
    assert_eq!(serde_json::to_value(config).unwrap(), file);
    assert!(serde_json::from_value::<KVS>(json!({"region": "eu-west-1"})).is_err());
}

#[test]
fn set_commands_update_one_target_and_validate_required_settings() {
    register_defaults();
    let defaults = DEFAULT_KVS.read();
    let mut config = Config::default();
    let error = config.set_kvs("identity_openid:staff comment='operations team'", &defaults).unwrap_err();
    assert!(error.to_string().contains("'config_url' is not optional"));
    assert!(config.sub(IDENTITY_OPEN_ID_SUB_SYS).is_empty());

    assert!(!config.set_kvs("identity_openid:staff enable=off", &defaults).unwrap());
    let edit = concat!(
        "identity_openid:staff config_url=https://id.example.org ",
        "comment='operations team' client_secret=sample-secret",
    );
    assert!(!config.set_kvs(edit, &defaults).unwrap());
    let staff = config.kv(IDENTITY_OPEN_ID_SUB_SYS, "staff");
    assert_eq!(staff.get_value(ENABLE), ENABLE_ON);
    assert_eq!(staff.get_value(COMMENT), "operations team");
    assert_eq!(staff.key_list(), ["enable", "config_url", "client_secret", "comment"]);
    assert!(config.kv(IDENTITY_OPEN_ID_SUB_SYS, DEFAULT).empty());
}

#[test]
fn set_commands_reject_missing_settings_and_single_target_suffixes() {
    register_defaults();
    let defaults = DEFAULT_KVS.read();
    let mut config = Config::default();
    for (input, diagnostic) in [
        ("", "input arguments cannot be empty"),
        ("api:extra requests_max=8", "only supports single target"),
        ("api", "must have key"),
        ("api unmatched=8", "cannot have empty keys"),
        ("retired subsystem=value", "unknown sub-system"),
    ] {
        let error = config.set_kvs(input, &defaults).unwrap_err();
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
    assert!(config.is_empty());
}

#[test]
fn bulk_config_reads_dynamic_and_restart_settings_and_ignores_comments() {
    register_defaults();
    let mut config = Config::default();
    let dynamic = b"# Shift limits\n\napi requests_max=6\nscanner speed=fast\n";
    assert!(config.read_config(&mut &dynamic[..]).unwrap());
    assert_eq!(config.kv(API_SUB_SYS, DEFAULT).get_value("requests_max"), "6");
    assert_eq!(config.kv(SCANNER_SUB_SYS, DEFAULT).get_value("speed"), "fast");

    let restart = b"site name=warehouse region=eu-west-2\napi requests_max=12\n";
    assert!(!config.read_config(&mut &restart[..]).unwrap());
    assert_eq!(config.kv(SITE_SUB_SYS, DEFAULT).get_value("region"), "eu-west-2");
    assert_eq!(config.kv(API_SUB_SYS, DEFAULT).get_value("requests_max"), "12");
    assert!(config.read_config(&mut &b"api:extra requests_max=1\n"[..]).is_err());
}

#[test]
fn updating_an_older_target_adds_missing_keys_without_overwriting_saved_values() {
    register_defaults();
    let defaults = DEFAULT_KVS.read();
    let mut config = Config::default();
    config.insert(API_SUB_SYS.into(), HashMap::from([(DEFAULT.into(), entries(&[("requests_max", "9")]))]));
    assert!(config.set_kvs("api list_quorum=optimal", &defaults).unwrap());
    let settings = config.kv(API_SUB_SYS, DEFAULT);
    assert_eq!(settings.get_value("requests_max"), "9");
    assert_eq!(settings.get_value("list_quorum"), "optimal");
    assert_eq!(settings.get_value("cluster_deadline"), "10s");
}

struct FailingReader;

impl Read for FailingReader {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "configuration source became unreadable"))
    }
}

#[test]
fn configuration_readers_propagate_input_errors() {
    let mut config = Config::default();
    for result in [
        config.read_config(&mut FailingReader).map(drop),
        config.del_from(&mut FailingReader),
        parse_config_target_id(&mut FailingReader).map(drop),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::PermissionDenied);
    }
    assert!(config.is_empty());
}

#[test]
fn deleting_keys_resets_defaults_and_drops_user_comments() {
    register_defaults();
    let mut config = Config::default();
    config.read_config(&mut &b"scanner speed=slow comment='reduce load'\n"[..]).unwrap();
    config.del_from(&mut &b"# Restore automatic scanner behavior\n\nscanner speed comment\n"[..]).unwrap();
    let scanner = config.kv(SCANNER_SUB_SYS, DEFAULT);
    assert_eq!(scanner.get_value("speed"), "default");
    assert!(!scanner.lookup(COMMENT).1);

    let error = config.del_kvs("scanner no_such_key").unwrap_err();
    let typed = error.downcast_ref::<ErrConfigNotFound>().unwrap();
    assert_eq!(typed.error(), "key no_such_key doesn't exist");
    assert_eq!(error.to_string(), typed.error());
    assert!(config.del_kvs("scanner:unexpected").is_err());
    assert!(config.del_kvs("unknown extra").is_err());

    config.insert("retired".into(), HashMap::from([(DEFAULT.into(), entries(&[(ENABLE, ENABLE_OFF)]))]));
    config.del_kvs("retired").unwrap();
    assert!(!config.contains_key("retired"));
    config.del_kvs("scanner").unwrap();
    assert!(config.kv(SCANNER_SUB_SYS, DEFAULT).empty());
    assert!(config.del_from(&mut &b"scanner\n"[..]).unwrap_err().to_string().contains("already deleted"));
}

#[test]
fn target_ids_are_deduplicated_and_reject_invalid_subsystems() {
    let file = b"# Active targets\n\nidentity_openid:staff\nidentity_openid:staff\nidentity_openid:contractors\napi\n";
    let targets = parse_config_target_id(&mut &file[..]).unwrap();
    assert_eq!(targets, HashMap::from([("staff".into(), true), ("contractors".into(), true), (DEFAULT.into(), true)]));
    let error = parse_config_target_id(&mut &b"site:uk\n"[..]).unwrap_err();
    assert!(error.to_string().contains("only supports single target"));
}

#[test]
fn diagnostics_redact_sensitive_values_without_altering_the_saved_configuration() {
    register_defaults();
    let mut config = Config::default();
    config.insert(
        IDENTITY_OPEN_ID_SUB_SYS.into(),
        HashMap::from([
            (
                "staff".into(),
                entries(&[
                    ("config_url", "https://id.internal"),
                    ("client_secret", "sample-secret"),
                    (COMMENT, "staff accounts"),
                ]),
            ),
            ("retired".into(), entries(&[("config_url", "")])),
        ]),
    );
    config.insert(API_SUB_SYS.into(), HashMap::from([(DEFAULT.into(), entries(&[("requests_max", "3")]))]));
    let snapshot = config.redact_sensitive_info();
    assert_eq!(snapshot.kv(IDENTITY_OPEN_ID_SUB_SYS, "staff").get_value("config_url"), "*redacted*");
    assert_eq!(snapshot.kv(IDENTITY_OPEN_ID_SUB_SYS, "staff").get_value("client_secret"), "*redacted*");
    assert_eq!(snapshot.kv(IDENTITY_OPEN_ID_SUB_SYS, "staff").get_value(COMMENT), "staff accounts");
    assert_eq!(snapshot.kv(IDENTITY_OPEN_ID_SUB_SYS, "retired").get_value("config_url"), "");
    assert_eq!(snapshot.kv(API_SUB_SYS, DEFAULT).get_value("requests_max"), "3");
    assert_eq!(config.kv(IDENTITY_OPEN_ID_SUB_SYS, "staff").get_value("client_secret"), "sample-secret");
}

#[test]
fn missing_configuration_defaults_and_unsupported_subsystems_report_distinct_sources() {
    register_defaults();
    let _environment = crate::pkg::env::lock_set_env();
    let empty = Config::default();
    assert_eq!(
        empty.resolve_config_param(IDENTITY_OPEN_ID_SUB_SYS, DEFAULT, "config_url", false),
        (String::new(), VALUE_SOURCE_DEF, false)
    );
    assert_eq!(
        empty.resolve_config_param(IDENTITY_LDAP_SUB_SYS, DEFAULT, "server_addr", false),
        (String::new(), VALUE_SOURCE_ABSENT, false)
    );
    let error = empty.get_resolved_config_params(IDENTITY_LDAP_SUB_SYS, DEFAULT, false).unwrap_err();
    assert!(error.to_string().contains("unknown subsystem: identity_ldap"));
    assert_eq!(
        empty.resolve_config_param(API_SUB_SYS, DEFAULT, "requests_max", false),
        (String::new(), VALUE_SOURCE_ABSENT, false)
    );
    assert!(empty.get_resolved_config_params(API_SUB_SYS, DEFAULT, false).is_err());
}

#[test]
fn effective_values_report_setting_precedence_and_hide_secrets() {
    register_defaults();
    let _environment = crate::pkg::env::lock_set_env();
    let mut config = Config::default();
    config.entry(IDENTITY_OPEN_ID_SUB_SYS.into()).or_default().insert(
        "partners".into(),
        entries(&[("config_url", "https://id.stored.example"), ("client_secret", "secret-from-disk")]),
    );
    let url = |target| config.resolve_config_param(IDENTITY_OPEN_ID_SUB_SYS, target, "config_url", false);
    assert_eq!(url("partners"), ("https://id.stored.example".into(), VALUE_SOURCE_CFG, false));
    assert_eq!(url(""), (String::new(), VALUE_SOURCE_DEF, false));
    let _override = EnvOverride::set("S3LITE_IDENTITY_OPENID_CONFIG_URL_partners", "https://id.override.example");
    assert_eq!(url("partners"), ("https://id.override.example".into(), VALUE_SOURCE_ENV, false));
    assert_eq!(
        config.resolve_config_param(IDENTITY_OPEN_ID_SUB_SYS, "partners", "client_secret", true),
        (String::new(), VALUE_SOURCE_CFG, true)
    );
    assert_eq!(
        config.resolve_config_param(IDENTITY_OPEN_ID_SUB_SYS, "partners", "unknown", true),
        (String::new(), VALUE_SOURCE_ABSENT, false)
    );
    let rows = config.get_resolved_config_params(IDENTITY_OPEN_ID_SUB_SYS, "partners", true).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.key == "config_url" && row.src == VALUE_SOURCE_ENV));
    assert!(rows.iter().any(|row| row.key == ENABLE && row.src == VALUE_SOURCE_DEF));
    let rows = config.get_resolved_config_params(IDENTITY_OPEN_ID_SUB_SYS, "partners", false).unwrap();
    assert!(rows.iter().any(|row| row.key == "client_secret" && row.value == "secret-from-disk"));
}

#[test]
fn admin_configuration_lists_environment_targets_and_omits_secret_values() {
    register_defaults();
    let _environment = crate::pkg::env::lock_set_env();
    let _url = EnvOverride::set("S3LITE_IDENTITY_OPENID_CONFIG_URL_east", "https://id.east.example");
    let _secret = EnvOverride::set("S3LITE_IDENTITY_OPENID_CLIENT_SECRET_east", "secret-from-environment");
    let _comment = EnvOverride::set("S3LITE_IDENTITY_OPENID_COMMENT_east", "local login");

    let mut config = Config::default();
    config.entry(IDENTITY_OPEN_ID_SUB_SYS.into()).or_default().insert(
        "west".into(),
        entries(&[
            ("config_url", "https://id.west.example"),
            ("client_secret", "secret-from-disk"),
            (COMMENT, "west login"),
        ]),
    );
    assert_eq!(config.get_available_targets(IDENTITY_OPEN_ID_SUB_SYS).unwrap(), [DEFAULT, "east", "west"]);
    assert_eq!(config.get_available_targets(API_SUB_SYS).unwrap(), [DEFAULT]);
    assert!(config.get_available_targets("retired").is_err());

    let infos = config.get_subsys_info(IDENTITY_OPEN_ID_SUB_SYS, "", true).unwrap();
    assert_eq!(infos.iter().map(|info| info.target.as_str()).collect::<Vec<_>>(), [DEFAULT, "east", "west"]);
    assert_eq!(infos[1].env_map["config_url"].value, "https://id.east.example");
    assert_eq!(infos[1].env_map[COMMENT].value, "local login");
    assert!(!infos[1].env_map.contains_key("client_secret"));
    assert!(!infos[2].config.lookup("client_secret").1);
    assert_eq!(infos[2].config.get_value(COMMENT), "west login");
    assert!(infos[0].config.empty());
}

#[test]
fn admin_detail_returns_explicitly_requested_values_and_redacts_configured_secrets() {
    register_defaults();
    let _environment = crate::pkg::env::lock_set_env();
    let _secret = EnvOverride::set("S3LITE_IDENTITY_OPENID_CLIENT_SECRET_east", "secret-from-environment");
    let _comment = EnvOverride::set("S3LITE_IDENTITY_OPENID_COMMENT_east", "local login");
    let mut config = Config(HashMap::from([(
        IDENTITY_OPEN_ID_SUB_SYS.into(),
        HashMap::from([("west".into(), entries(&[("client_secret", "secret-from-disk")]))]),
    )]));

    let unredacted = config.get_subsys_info(IDENTITY_OPEN_ID_SUB_SYS, "east", false).unwrap();
    assert_eq!(unredacted.len(), 1);
    assert_eq!(unredacted[0].env_map["client_secret"].value, "secret-from-environment");
    let west = config.get_subsys_info(IDENTITY_OPEN_ID_SUB_SYS, "west", false).unwrap();
    assert_eq!(west[0].config.get_value("client_secret"), "secret-from-disk");
    config.entry(IDENTITY_OPEN_ID_SUB_SYS.into()).or_default().get_mut("west").unwrap().set("client_secret", "");
    let west = config.get_subsys_info(IDENTITY_OPEN_ID_SUB_SYS, "west", true).unwrap();
    assert_eq!(west[0].config.lookup("client_secret"), (String::new(), true));
    let rows = config.get_resolved_config_params(IDENTITY_OPEN_ID_SUB_SYS, "east", true).unwrap();
    assert!(rows.iter().any(|row| row.key == COMMENT && row.value == "local login" && row.src == VALUE_SOURCE_ENV));
    let error = config.get_subsys_info(IDENTITY_OPEN_ID_SUB_SYS, "old", true).unwrap_err();
    assert!(error.to_string().contains("no target `old`"));
    let error = config.get_subsys_info("retired", DEFAULT, true).unwrap_err();
    assert!(error.to_string().contains("unknown subsystem: retired"));
    assert!(Config::default().get_target_kvs(IDENTITY_OPEN_ID_SUB_SYS, DEFAULT, false).empty());
}

#[test]
fn configuration_validation_names_unknown_keys_without_printing_values() {
    register_defaults();
    let _environment = crate::pkg::env::lock_set_env();
    let mut config = Config::default();
    assert_eq!(config.get_available_targets(IDENTITY_OPEN_ID_SUB_SYS).unwrap(), [DEFAULT]);
    config.check_valid_keys(API_SUB_SYS, &[]).unwrap();
    let _valid = EnvOverride::set("S3LITE_IDENTITY_OPENID_CONFIG_URL_east", "https://id.east.example");
    config.check_valid_keys(IDENTITY_OPEN_ID_SUB_SYS, &[]).unwrap();
    {
        let _invalid = EnvOverride::set("S3LITE_IDENTITY_OPENID_UNKNOWN_east", "sensitive-value");
        let error = config.check_valid_keys(IDENTITY_OPEN_ID_SUB_SYS, &[]).unwrap_err().to_string();
        assert!(error.contains("S3LITE_IDENTITY_OPENID_UNKNOWN_east"));
        assert!(!error.contains("sensitive-value"));
    }
    config.insert(
        IDENTITY_OPEN_ID_SUB_SYS.into(),
        HashMap::from([("staff".into(), entries(&[("unknown_key", "private-value")]))]),
    );
    let error = config.check_valid_keys(IDENTITY_OPEN_ID_SUB_SYS, &[]).unwrap_err().to_string();
    assert!(error.contains("invalid keys (unknown_key) for 'identity_openid:staff'"));
    assert!(!error.contains("private-value"));
    config.get_mut(IDENTITY_OPEN_ID_SUB_SYS).unwrap().insert("staff".into(), entries(&[(ENABLE, ENABLE_OFF)]));
    config.check_valid_keys(IDENTITY_OPEN_ID_SUB_SYS, &[]).unwrap();
    let error = config.check_valid_keys("retired", &[]).unwrap_err();
    assert!(error.to_string().contains("Subsystem retired does not exist"));
}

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
        let targets = super::keys_env::env_target_prefixes(IDENTITY_OPEN_ID_SUB_SYS, &parameters);
        assert_eq!(targets.len(), 1);
        assert_eq!(
            targets["S3LITE_IDENTITY_OPENID_REDIRECT_URI_DYNAMIC_staff"],
            "S3LITE_IDENTITY_OPENID_REDIRECT_URI_DYNAMIC_"
        );
    }
    let error = super::keys_env::check_unknown_env_vars(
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
