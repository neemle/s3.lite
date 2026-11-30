use super::*;

#[test]
fn boolean_text_has_legacy_spellings_and_canonical_output() {
    for text in ["1", "t", "T", "true", "TRUE", "True", "on", "ON", "On", "EnAbLeD"] {
        assert_eq!(parse_bool_flag(text).unwrap().to_string(), "on", "{text}");
    }
    for text in ["0", "f", "F", "false", "FALSE", "False", "off", "OFF", "Off", "dIsAbLeD"] {
        assert_eq!(parse_bool_flag(text).unwrap().to_string(), "off", "{text}");
    }
    assert_eq!(parse_bool_flag("auto").unwrap_err().to_string(), "ParseBool: parsing 'auto': invalid syntax");
    assert_eq!(format_bool(true), "on");
    assert_eq!(format_bool(false), "off");
}

#[test]
fn serialized_flags_use_strings_and_an_empty_string_enables_the_flag() {
    assert_eq!(serde_json::to_string(&BoolFlag(false)).unwrap(), r#""off""#);
    assert_eq!(serde_json::from_str::<BoolFlag>(r#""""#).unwrap(), BoolFlag(true));
    assert_eq!(serde_json::from_str::<BoolFlag>(r#""Off""#).unwrap(), BoolFlag(false));
    assert!(serde_json::from_str::<BoolFlag>(r#""auto""#).unwrap_err().to_string().contains("invalid syntax"));
    assert!(serde_json::from_str::<BoolFlag>("true").unwrap_err().to_string().contains("expected a string"));
}

#[test]
fn proxy_allow_list_normalizes_networks_and_keeps_hosts_specific() {
    let allowed = parse_trusted_proxies("192.0.2.55/24, 198.51.100.7;\t2001:db8:1::7\r\n", "trusted proxy").unwrap();
    assert_eq!(allowed.len(), 3);
    assert_eq!(allowed.0[0].to_string(), "192.0.2.0/24");
    for address in ["192.0.2.1", "198.51.100.7", "2001:db8:1::7"] {
        assert!(allowed.includes(address), "{address}");
    }
    for address in ["192.0.3.1", "198.51.100.8", "2001:db8:1::8", "198.51.100.7:9000"] {
        assert!(!allowed.includes(address), "{address}");
    }
    assert!(!parse_trusted_proxies("", "trusted proxy").unwrap().includes("192.0.2.1"));
}

#[test]
fn proxy_allow_list_rejects_catch_all_prefixes_and_unparseable_hosts() {
    for prefix in ["0.0.0.0/0", "::/0"] {
        let error = parse_trusted_proxies(prefix, "trusted proxy").unwrap_err();
        assert_eq!(error.to_string(), format!("trusted proxy {prefix:?} is too broad"));
    }
    let error = parse_trusted_proxies("proxy.example", "trusted proxy").unwrap_err();
    assert_eq!(error.to_string(), "invalid trusted proxy \"proxy.example\"");
}

#[test]
fn a_legacy_region_is_migrated_only_when_configured() {
    let mut config = Config::default();
    set_region(&mut config, "");
    assert!(config.sub(REGION_SUB_SYS).is_empty());
    set_region(&mut config, "eu-west-1");
    set_region(&mut config, "");
    assert_eq!(config.kv(REGION_SUB_SYS, DEFAULT).get_value(REGION_NAME), "eu-west-1");
}

#[test]
fn site_help_preserves_key_order_and_keeps_sensitive_flags_internal() {
    assert_eq!(SITE_HELP.iter().map(|entry| entry.key.as_str()).collect::<Vec<_>>(), [NAME_KEY, REGION_KEY, COMMENT]);
    let (legacy, found) = REGION_HELP.lookup(REGION_NAME);
    assert!(found && legacy.description.starts_with("[DEPRECATED]"));
    let mut help = REGION_HELP.clone();
    let (missing, found) = help.lookup(REGION_KEY);
    assert!(!found && missing.key.is_empty());
    help.push(HelpKV {
        key: "token".into(),
        sensitive: true,
        secret: true,
        multiple_targets: true,
        ..Default::default()
    });
    let json = serde_json::to_value(&help).unwrap();
    assert_eq!(json[2]["key"], "token");
    assert_eq!(json[2]["multipleTargets"], true);
    assert!(json[2].get("sensitive").is_none());
    assert!(json[2].get("secret").is_none());
}

#[test]
fn help_shows_only_nonempty_defaults() {
    let mut defaults = KVS::default();
    defaults.push(KV { key: REGION_KEY.into(), value: "eu-west-1".into(), ..Default::default() });
    defaults.push(KV { key: NAME_KEY.into(), ..Default::default() });
    assert_eq!(default_help_postfix(&defaults, REGION_KEY), " (default: 'eu-west-1')");
    assert_eq!(default_help_postfix(&defaults, NAME_KEY), "");
    assert_eq!(default_help_postfix(&defaults, COMMENT), "");
}
