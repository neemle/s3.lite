use super::*;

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
