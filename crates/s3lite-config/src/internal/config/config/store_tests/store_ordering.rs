use super::*;

pub(super) fn entries(pairs: &[(&str, &str)]) -> KVS {
    KVS(pairs.iter().map(|&(key, value)| KV { key: key.into(), value: value.into(), ..Default::default() }).collect())
}

pub(super) fn register_defaults() {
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
