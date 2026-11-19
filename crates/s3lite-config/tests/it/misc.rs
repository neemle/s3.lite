//! BoolFlag, ParseBool, trusted proxies, help, site/region lookup, the legacy region migration and the UI errors.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, BoolFlag};

#[test]
fn parse_bool_accepts_the_go_forms_plus_on_off_enabled() {
    for input in ["1", "t", "T", "true", "TRUE", "True", "on", "ON", "On", "enabled", "Enabled"] {
        assert!(config::parse_bool(input).unwrap(), "{input}");
    }
    for f in ["0", "f", "F", "false", "FALSE", "False", "off", "OFF", "Off", "disabled", "DISABLED"] {
        assert!(!config::parse_bool(f).unwrap(), "{f}");
    }
    for bad in ["", "yes", "no", "2", " true"] {
        let error = config::parse_bool(bad).unwrap_err().to_string();
        assert!(error.contains("invalid syntax"), "{bad:?}: {error}");
    }
    assert_eq!(config::format_bool(true), "on");
    assert_eq!(config::format_bool(false), "off");
}

#[test]
fn bool_flag_text_and_json() {
    assert_eq!(BoolFlag(true).string(), "on");
    assert_eq!(BoolFlag(false).to_string(), "off");
    assert_eq!(config::parse_bool_flag("off").unwrap(), BoolFlag(false));
    assert!(config::parse_bool_flag("maybe").is_err());
    assert_eq!(serde_json::to_string(&BoolFlag(true)).unwrap(), "\"on\"");
    assert_eq!(BoolFlag(false).marshal_json().unwrap(), b"\"off\"");
    assert_eq!(serde_json::from_str::<BoolFlag>("\"disabled\"").unwrap(), BoolFlag(false));
    assert_eq!(serde_json::from_str::<BoolFlag>("\"\"").unwrap(), BoolFlag(true), "an empty string is valid and means on");
    assert!(serde_json::from_str::<BoolFlag>("\"nope\"").is_err());
    assert!(serde_json::from_str::<BoolFlag>("true").is_err(), "only strings are accepted");
    let mut f = BoolFlag(false);
    f.unmarshal_json(b"\"on\"").unwrap();
    assert_eq!(f, BoolFlag(true));
    f.unmarshal_json(b"\"off\"").unwrap();
    assert_eq!(f, BoolFlag(false));
    f.unmarshal_json(b"\"\"").unwrap();
    assert_eq!(f, BoolFlag(true));
    assert!(f.unmarshal_json(b"\"bad\"").is_err());
    assert!(f.unmarshal_json(b"12").is_err());
    assert_eq!(f, BoolFlag(true), "a failed update leaves the value");
}

#[test]
fn trusted_proxies_parse_and_match() {
    let trusted_proxies = config::parse_trusted_proxies("10.0.0.0/8, 192.168.1.5;::1\n2001:db8::/32\t172.16.0.9", "proxy list").unwrap();
    assert_eq!(trusted_proxies.len(), 5);
    assert!(trusted_proxies.includes("10.1.2.3"));
    assert!(trusted_proxies.includes("192.168.1.5"));
    assert!(!trusted_proxies.includes("192.168.1.6"));
    assert!(trusted_proxies.includes("::1"));
    assert!(trusted_proxies.includes("2001:db8::7"));
    assert!(!trusted_proxies.includes("2001:db9::1"));
    assert!(!trusted_proxies.includes("not an ip"));
    assert!(!trusted_proxies.includes(""));
    // host bits of a prefix are masked
    let wide_trusted_proxies = config::parse_trusted_proxies("10.1.2.3/8", "x").unwrap();
    assert!(wide_trusted_proxies.includes("10.9.9.9"));
}

#[test]
fn trusted_proxies_reject_catch_all_and_garbage() {
    let error = config::parse_trusted_proxies("0.0.0.0/0", "trusted proxies").unwrap_err().to_string();
    assert!(error.contains("trusted proxies") && error.contains("too broad"), "{error}");
    assert!(config::parse_trusted_proxies("::/0", "w").is_err());
    assert!(config::parse_trusted_proxies("1.2.3.4, bogus", "w").unwrap_err().to_string().contains("invalid w"));
    let empty = config::parse_trusted_proxies("  ,; ", "w").unwrap();
    assert_eq!(empty.len(), 0);
    assert!(!empty.includes("1.2.3.4"), "an empty list trusts nobody");
    assert!(!config::TrustedProxies::default().includes("127.0.0.1"));
}

#[test]
fn help_lookup_and_postfix() {
    let site_help = config::SITE_HELP.clone();
    let (kv, ok) = site_help.lookup("name");
    assert!(ok);
    assert_eq!(kv.type_, "string");
    assert!(kv.optional);
    assert!(!site_help.lookup("nope").1);
    assert_eq!(site_help.lookup("comment").0.description, config::DEFAULT_COMMENT);
    let test_kvs = kvs(&[("a", "v"), ("b", "")]);
    assert_eq!(config::default_help_postfix(&test_kvs, "a"), " (default: 'v')");
    assert_eq!(config::default_help_postfix(&test_kvs, "b"), "");
    assert_eq!(config::default_help_postfix(&test_kvs, "missing"), "");
    assert_eq!(config::REGION_HELP.len(), 2);
    let json = serde_json::to_value(&site_help).unwrap();
    assert_eq!(json[0]["key"], "name");
    assert_eq!(json[0]["optional"], true);
    assert!(json[0].get("Sensitive").is_none(), "sensitive/secret flags never leave the process");
}

#[test]
fn site_lookup_defaults_and_validation() {
    let _e = clean();
    let site = config::lookup_site(&kvs(&[("name", ""), ("region", "")]), &kvs(&[("name", "")])).unwrap();
    assert_eq!((site.name().as_str(), site.region().as_str()), ("", ""));
    let site = config::lookup_site(&kvs(&[("name", "rack-0"), ("region", "us-west-1")]), &config::KVS::default()).unwrap();
    assert_eq!((site.name().as_str(), site.region().as_str()), ("rack-0", "us-west-1"));
    // the legacy region sub-system is consulted when the site has none
    let site = config::lookup_site(&kvs(&[]), &kvs(&[("name", "legacy-region")])).unwrap();
    assert_eq!(site.region(), "legacy-region");
}

#[test]
fn site_lookup_rejects_invalid_values() {
    let _e = clean();
    let error = config::lookup_site(&kvs(&[("region", "9bad")]), &kvs(&[])).unwrap_err().to_string();
    assert!(error.contains("region '9bad' is invalid"), "{error}");
    let error = config::lookup_site(&kvs(&[("name", "Bad Name")]), &kvs(&[])).unwrap_err().to_string();
    assert!(error.contains("site name 'Bad Name' is invalid"), "{error}");
    let error = config::lookup_site(&kvs(&[("bogus", "x")]), &kvs(&[])).unwrap_err().to_string();
    assert!(error.contains("invalid keys (bogus) for 'site'"), "{error}");
    let error = config::lookup_site(&kvs(&[]), &kvs(&[("bogus", "x")])).unwrap_err().to_string();
    assert!(error.contains("could not load region from legacy configuration"), "{error}");
}

#[test]
fn site_lookup_reads_the_env_overrides() {
    let _e = env_with(&[("S3LITE_SITE_NAME", "from-env"), ("S3LITE_SITE_REGION", "eu-north-1")]);
    let site = config::lookup_site(&kvs(&[("name", "stored"), ("region", "stored-region")]), &kvs(&[])).unwrap();
    assert_eq!((site.name().as_str(), site.region().as_str()), ("from-env", "eu-north-1"));
    drop(_e);
    // S3LITE_REGION and the legacy S3LITE_REGION_NAME win over the site region
    let _e = env_with(&[("S3LITE_REGION", "us-east-2")]);
    assert_eq!(config::lookup_site(&kvs(&[("region", "other")]), &kvs(&[])).unwrap().region(), "us-east-2");
    drop(_e);
    let _e = env_with(&[("S3LITE_REGION_NAME", "legacy-env-1")]);
    assert_eq!(config::lookup_site(&kvs(&[("region", "other")]), &kvs(&[])).unwrap().region(), "legacy-env-1");
}

#[test]
fn site_update_replaces_name_and_region() {
    let mut site = config::Site::default();
    site.update(config::Site { name: "n".into(), region: "r".into() });
    assert_eq!((site.name().as_str(), site.region().as_str()), ("n", "r"));
}

#[test]
fn worm_lookup_reads_env() {
    let _e = clean();
    assert!(!config::lookup_worm().unwrap());
    drop(_e);
    let _e = env_with(&[("S3LITE_WORM", "on")]);
    assert!(config::lookup_worm().unwrap());
    drop(_e);
    let _e = env_with(&[("S3LITE_WORM", "sometimes")]);
    assert!(config::lookup_worm().is_err());
}

#[test]
fn set_region_migrates_the_legacy_region() {
    let mut test_config = config::Config::default();
    config::set_region(&mut test_config, "");
    assert!(test_config.is_empty(), "an empty name is no migration");
    config::set_region(&mut test_config, "us-west-2");
    assert_eq!(test_config.kv("region", "_").get_value("name"), "us-west-2");
}

#[test]
fn credential_defaults() {
    assert_eq!(config::DEFAULT_CREDENTIAL_KVS.get_value("access_key"), "minioadmin");
    assert_eq!(config::DEFAULT_CREDENTIAL_KVS.get_value("secret_key"), "minioadmin");
}

#[test]
fn constants_are_the_contract_with_mc() {
    assert_eq!(config::DEFAULT, "_");
    assert_eq!(config::ENABLE, "enable");
    assert_eq!(config::COMMENT, "comment");
    assert_eq!(config::ENABLE_ON, "on");
    assert_eq!(config::ENABLE_OFF, "off");
    assert_eq!(config::SUB_SYSTEM_SEPARATOR, ":");
    assert_eq!(config::KV_SEPARATOR, "=");
    assert_eq!(config::KV_NEWLINE, "\n");
    assert_eq!(config::ENV_PREFIX, "S3LITE_");
    assert_eq!(config::ENV_WORD_DELIMITER, "_");
    assert_eq!(config::VALUE_SEPARATOR, ",");
    assert_eq!(config::MIN_EXPIRATION, 900);
    assert_eq!(config::MAX_EXPIRATION, 31_536_000);
    assert_eq!(config::ENV_ROOT_USER, "S3LITE_ROOT_USER");
    assert_eq!(config::ENV_ROOT_PASSWORD, "S3LITE_ROOT_PASSWORD");
}

#[test]
fn sub_system_sets() {
    assert_eq!(config::SUB_SYSTEMS.length(), 33);
    for sub_system in ["api", "storage_class", "identity_openid", "notify_webhook", "audit_kafka", "ilm"] {
        assert!(config::SUB_SYSTEMS.includes(sub_system), "{sub_system}");
    }
    assert!(config::SUB_SYSTEMS_DYNAMIC.includes("api") && !config::SUB_SYSTEMS_DYNAMIC.includes("site"));
    assert!(config::SUB_SYSTEMS_SINGLE_TARGETS.includes("site") && !config::SUB_SYSTEMS_SINGLE_TARGETS.includes("notify_webhook"));
    assert_eq!(config::NOTIFY_SUB_SYSTEMS.length(), 10);
    assert_eq!(config::LOGGER_SUB_SYSTEMS.length(), 3);
    assert!(config::RESOLVABLE_SUBSYSTEMS.includes("identity_openid"));
}

#[test]
fn registering_help_and_defaults_extends_the_registry() {
    let _e = clean();
    config::register_help_deprecated_sub_sys([("zz_depr".to_string(), config::HelpKV { key: "k".into(), ..Default::default() })].into());
    assert!(config::HELP_DEPRECATED_SUB_SYS_MAP.read().contains_key("zz_depr"));
    assert!(config::DEFAULT_KVS.read().contains_key("api"));
    assert!(config::HELP_SUB_SYS_MAP.read().contains_key("api"));
}

#[test]
fn ui_errors_carry_message_action_and_hint() {
    let config_error = config::err_invalid_fso_sync_value(None);
    assert_eq!(config_error.msg, "Invalid O_SYNC value");
    assert!(config_error.hint.contains("`on` and `off`"));
    assert_eq!(config_error.error(), "Invalid O_SYNC value", "without a detail the message is the text");
    let cause = anyhow::anyhow!("underlying");
    let config_error = config::err_invalid_credentials(Some(&cause));
    assert_eq!(config_error.error(), "underlying", "the detail wins when there is one");
    assert_eq!(config_error.to_string(), "underlying");
    assert_eq!(config::Err::default().error(), "<nil>");
    let hint = config::Err::default().msg("replaced").hint("h".to_string());
    assert_eq!((hint.msg.as_str(), hint.hint.as_str()), ("replaced", "h"));
    assert_eq!(config::Err::default().msgf(format!("{}-{}", 1, 2)).msg, "1-2");
    assert_eq!(config_error.duplicate().detail, config_error.detail);
}

#[test]
fn err_fn_builders() {
    let f = config::new_err_fn("msg", "act", "hint");
    let config_error = f(None);
    assert_eq!((config_error.msg.as_str(), config_error.action.as_str(), config_error.hint.as_str(), config_error.detail.as_str()), ("msg", "act", "hint", ""));
    let cause = anyhow::anyhow!("why");
    assert_eq!(f(Some(&cause)).detail, "why");
}
