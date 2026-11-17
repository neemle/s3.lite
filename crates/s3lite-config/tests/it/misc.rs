//! BoolFlag, ParseBool, trusted proxies, help, site/region lookup, the legacy region migration and the UI errors.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, BoolFlag};

#[test]
fn parse_bool_accepts_the_go_forms_plus_on_off_enabled() {
    for t in ["1", "t", "T", "true", "TRUE", "True", "on", "ON", "On", "enabled", "Enabled"] {
        assert!(config::ParseBool(t).unwrap(), "{t}");
    }
    for f in ["0", "f", "F", "false", "FALSE", "False", "off", "OFF", "Off", "disabled", "DISABLED"] {
        assert!(!config::ParseBool(f).unwrap(), "{f}");
    }
    for bad in ["", "yes", "no", "2", " true"] {
        let err = config::ParseBool(bad).unwrap_err().to_string();
        assert!(err.contains("invalid syntax"), "{bad:?}: {err}");
    }
    assert_eq!(config::FormatBool(true), "on");
    assert_eq!(config::FormatBool(false), "off");
}

#[test]
fn bool_flag_text_and_json() {
    assert_eq!(BoolFlag(true).String(), "on");
    assert_eq!(BoolFlag(false).to_string(), "off");
    assert_eq!(config::ParseBoolFlag("off").unwrap(), BoolFlag(false));
    assert!(config::ParseBoolFlag("maybe").is_err());
    assert_eq!(serde_json::to_string(&BoolFlag(true)).unwrap(), "\"on\"");
    assert_eq!(BoolFlag(false).MarshalJSON().unwrap(), b"\"off\"");
    assert_eq!(serde_json::from_str::<BoolFlag>("\"disabled\"").unwrap(), BoolFlag(false));
    assert_eq!(serde_json::from_str::<BoolFlag>("\"\"").unwrap(), BoolFlag(true), "an empty string is valid and means on");
    assert!(serde_json::from_str::<BoolFlag>("\"nope\"").is_err());
    assert!(serde_json::from_str::<BoolFlag>("true").is_err(), "only strings are accepted");
    let mut f = BoolFlag(false);
    f.UnmarshalJSON(b"\"on\"").unwrap();
    assert_eq!(f, BoolFlag(true));
    f.UnmarshalJSON(b"\"off\"").unwrap();
    assert_eq!(f, BoolFlag(false));
    f.UnmarshalJSON(b"\"\"").unwrap();
    assert_eq!(f, BoolFlag(true));
    assert!(f.UnmarshalJSON(b"\"bad\"").is_err());
    assert!(f.UnmarshalJSON(b"12").is_err());
    assert_eq!(f, BoolFlag(true), "a failed update leaves the value");
}

#[test]
fn trusted_proxies_parse_and_match() {
    let p = config::ParseTrustedProxies("10.0.0.0/8, 192.168.1.5;::1\n2001:db8::/32\t172.16.0.9", "proxy list").unwrap();
    assert_eq!(p.len(), 5);
    assert!(p.Contains("10.1.2.3"));
    assert!(p.Contains("192.168.1.5"));
    assert!(!p.Contains("192.168.1.6"));
    assert!(p.Contains("::1"));
    assert!(p.Contains("2001:db8::7"));
    assert!(!p.Contains("2001:db9::1"));
    assert!(!p.Contains("not an ip"));
    assert!(!p.Contains(""));
    // host bits of a prefix are masked
    let q = config::ParseTrustedProxies("10.1.2.3/8", "x").unwrap();
    assert!(q.Contains("10.9.9.9"));
}

#[test]
fn trusted_proxies_reject_catch_all_and_garbage() {
    let err = config::ParseTrustedProxies("0.0.0.0/0", "trusted proxies").unwrap_err().to_string();
    assert!(err.contains("trusted proxies") && err.contains("too broad"), "{err}");
    assert!(config::ParseTrustedProxies("::/0", "w").is_err());
    assert!(config::ParseTrustedProxies("1.2.3.4, bogus", "w").unwrap_err().to_string().contains("invalid w"));
    let empty = config::ParseTrustedProxies("  ,; ", "w").unwrap();
    assert_eq!(empty.len(), 0);
    assert!(!empty.Contains("1.2.3.4"), "an empty list trusts nobody");
    assert!(!config::TrustedProxies::default().Contains("127.0.0.1"));
}

#[test]
fn help_lookup_and_postfix() {
    let h = config::SiteHelp.clone();
    let (kv, ok) = h.Lookup("name");
    assert!(ok);
    assert_eq!(kv.Type, "string");
    assert!(kv.Optional);
    assert!(!h.Lookup("nope").1);
    assert_eq!(h.Lookup("comment").0.Description, config::DefaultComment);
    let d = kvs(&[("a", "v"), ("b", "")]);
    assert_eq!(config::DefaultHelpPostfix(&d, "a"), " (default: 'v')");
    assert_eq!(config::DefaultHelpPostfix(&d, "b"), "");
    assert_eq!(config::DefaultHelpPostfix(&d, "missing"), "");
    assert_eq!(config::RegionHelp.len(), 2);
    let json = serde_json::to_value(&h).unwrap();
    assert_eq!(json[0]["key"], "name");
    assert_eq!(json[0]["optional"], true);
    assert!(json[0].get("Sensitive").is_none(), "sensitive/secret flags never leave the process");
}

#[test]
fn site_lookup_defaults_and_validation() {
    let _e = clean();
    let s = config::LookupSite(&kvs(&[("name", ""), ("region", "")]), &kvs(&[("name", "")])).unwrap();
    assert_eq!((s.Name().as_str(), s.Region().as_str()), ("", ""));
    let s = config::LookupSite(&kvs(&[("name", "rack-0"), ("region", "us-west-1")]), &config::KVS::default()).unwrap();
    assert_eq!((s.Name().as_str(), s.Region().as_str()), ("rack-0", "us-west-1"));
    // the legacy region sub-system is consulted when the site has none
    let s = config::LookupSite(&kvs(&[]), &kvs(&[("name", "legacy-region")])).unwrap();
    assert_eq!(s.Region(), "legacy-region");
}

#[test]
fn site_lookup_rejects_invalid_values() {
    let _e = clean();
    let err = config::LookupSite(&kvs(&[("region", "9bad")]), &kvs(&[])).unwrap_err().to_string();
    assert!(err.contains("region '9bad' is invalid"), "{err}");
    let err = config::LookupSite(&kvs(&[("name", "Bad Name")]), &kvs(&[])).unwrap_err().to_string();
    assert!(err.contains("site name 'Bad Name' is invalid"), "{err}");
    let err = config::LookupSite(&kvs(&[("bogus", "x")]), &kvs(&[])).unwrap_err().to_string();
    assert!(err.contains("invalid keys (bogus) for 'site'"), "{err}");
    let err = config::LookupSite(&kvs(&[]), &kvs(&[("bogus", "x")])).unwrap_err().to_string();
    assert!(err.contains("could not load region from legacy configuration"), "{err}");
}

#[test]
fn site_lookup_reads_the_env_overrides() {
    let _e = env_with(&[("S3LITE_SITE_NAME", "from-env"), ("S3LITE_SITE_REGION", "eu-north-1")]);
    let s = config::LookupSite(&kvs(&[("name", "stored"), ("region", "stored-region")]), &kvs(&[])).unwrap();
    assert_eq!((s.Name().as_str(), s.Region().as_str()), ("from-env", "eu-north-1"));
    drop(_e);
    // S3LITE_REGION and the legacy S3LITE_REGION_NAME win over the site region
    let _e = env_with(&[("S3LITE_REGION", "us-east-2")]);
    assert_eq!(config::LookupSite(&kvs(&[("region", "other")]), &kvs(&[])).unwrap().Region(), "us-east-2");
    drop(_e);
    let _e = env_with(&[("S3LITE_REGION_NAME", "legacy-env-1")]);
    assert_eq!(config::LookupSite(&kvs(&[("region", "other")]), &kvs(&[])).unwrap().Region(), "legacy-env-1");
}

#[test]
fn site_update_replaces_name_and_region() {
    let mut s = config::Site::default();
    s.Update(config::Site { name: "n".into(), region: "r".into() });
    assert_eq!((s.Name().as_str(), s.Region().as_str()), ("n", "r"));
}

#[test]
fn worm_lookup_reads_env() {
    let _e = clean();
    assert!(!config::LookupWorm().unwrap());
    drop(_e);
    let _e = env_with(&[("S3LITE_WORM", "on")]);
    assert!(config::LookupWorm().unwrap());
    drop(_e);
    let _e = env_with(&[("S3LITE_WORM", "sometimes")]);
    assert!(config::LookupWorm().is_err());
}

#[test]
fn set_region_migrates_the_legacy_region() {
    let mut c = config::Config::default();
    config::SetRegion(&mut c, "");
    assert!(c.is_empty(), "an empty name is no migration");
    config::SetRegion(&mut c, "us-west-2");
    assert_eq!(c.kv("region", "_").Get("name"), "us-west-2");
}

#[test]
fn credential_defaults() {
    assert_eq!(config::DefaultCredentialKVS.Get("access_key"), "minioadmin");
    assert_eq!(config::DefaultCredentialKVS.Get("secret_key"), "minioadmin");
}

#[test]
fn constants_are_the_contract_with_mc() {
    assert_eq!(config::Default, "_");
    assert_eq!(config::Enable, "enable");
    assert_eq!(config::Comment, "comment");
    assert_eq!(config::EnableOn, "on");
    assert_eq!(config::EnableOff, "off");
    assert_eq!(config::SubSystemSeparator, ":");
    assert_eq!(config::KvSeparator, "=");
    assert_eq!(config::KvNewline, "\n");
    assert_eq!(config::EnvPrefix, "S3LITE_");
    assert_eq!(config::EnvWordDelimiter, "_");
    assert_eq!(config::ValueSeparator, ",");
    assert_eq!(config::MinExpiration, 900);
    assert_eq!(config::MaxExpiration, 31_536_000);
    assert_eq!(config::EnvRootUser, "S3LITE_ROOT_USER");
    assert_eq!(config::EnvRootPassword, "S3LITE_ROOT_PASSWORD");
}

#[test]
fn sub_system_sets() {
    assert_eq!(config::SubSystems.Len(), 37);
    for s in ["api", "storage_class", "identity_openid", "notify_webhook", "lambda_webhook", "audit_kafka", "ilm", "callhome"] {
        assert!(config::SubSystems.Contains(s), "{s}");
    }
    assert!(config::SubSystemsDynamic.Contains("api") && !config::SubSystemsDynamic.Contains("site"));
    assert!(config::SubSystemsSingleTargets.Contains("site") && !config::SubSystemsSingleTargets.Contains("notify_webhook"));
    assert_eq!(config::NotifySubSystems.Len(), 10);
    assert_eq!(config::LambdaSubSystems.Len(), 1);
    assert_eq!(config::LoggerSubSystems.Len(), 3);
    assert!(config::resolvableSubsystems.Contains("identity_openid"));
}

#[test]
fn registering_help_and_defaults_extends_the_registry() {
    let _e = clean();
    config::RegisterHelpDeprecatedSubSys([("zz_depr".to_string(), config::HelpKV { Key: "k".into(), ..Default::default() })].into());
    assert!(config::HelpDeprecatedSubSysMap.read().contains_key("zz_depr"));
    assert!(config::DefaultKVS.read().contains_key("api"));
    assert!(config::HelpSubSysMap.read().contains_key("api"));
}

#[test]
fn ui_errors_carry_message_action_and_hint() {
    let e = config::ErrInvalidBrowserValue(None);
    assert_eq!(e.msg, "Invalid console value");
    assert!(e.hint.contains("`on` and `off`"));
    assert_eq!(e.Error(), "Invalid console value", "without a detail the message is the text");
    let cause = anyhow::anyhow!("underlying");
    let e = config::ErrInvalidCredentials(Some(&cause));
    assert_eq!(e.Error(), "underlying", "the detail wins when there is one");
    assert_eq!(e.to_string(), "underlying");
    assert_eq!(config::Err::default().Error(), "<nil>");
    let m = config::Err::default().Msg("replaced").Hint("h".to_string());
    assert_eq!((m.msg.as_str(), m.hint.as_str()), ("replaced", "h"));
    assert_eq!(config::Err::default().Msgf(format!("{}-{}", 1, 2)).msg, "1-2");
    assert_eq!(e.Clone().detail, e.detail);
}

#[test]
fn every_ui_error_is_populated() {
    use config::*;
    let all: Vec<fn(Option<&anyhow::Error>) -> Err> = vec![
        ErrInvalidXLValue, ErrInvalidBrowserValue, ErrInvalidFSOSyncValue, ErrOverlappingDomainValue,
        ErrInvalidDomainValue, ErrInvalidErasureSetSize, ErrInvalidWormValue, ErrInvalidConfigDecryptionKey,
        ErrInvalidCredentials, ErrInvalidRootUserCredentials, ErrMissingEnvCredentialRootUser,
        ErrMissingEnvCredentialRootPassword, ErrMissingEnvCredentialAccessKey, ErrMissingEnvCredentialSecretKey,
        ErrInvalidErasureEndpoints, ErrInvalidNumberOfErasureEndpoints, ErrStorageClassValue,
        ErrUnexpectedBackendVersion, ErrInvalidAddressFlag, ErrInvalidEndpoint, ErrUnsupportedBackend,
        ErrUnableToWriteInBackend, ErrPortAlreadyInUse, ErrPortAccess, ErrTLSReadError, ErrTLSUnexpectedData,
        ErrTLSNoPassword, ErrNoCertsAndHTTPSEndpoints, ErrCertsAndHTTPEndpoints, ErrTLSWrongPassword,
        ErrUnexpectedError, ErrInvalidCompressionIncludesValue, ErrInvalidReplicationWorkersValue,
        ErrInvalidTransitionWorkersValue, ErrInvalidBatchKeyRotationWorkersWait,
        ErrInvalidBatchReplicationWorkersWait, ErrInvalidBatchExpirationWorkersWait,
    ];
    for f in &all {
        let e = f(None);
        assert!(!e.msg.is_empty());
        assert!(!e.action.is_empty() || !e.hint.is_empty() || !e.msg.is_empty());
    }
    assert_eq!(all.len(), 37);
}

#[test]
fn error_to_err_maps_io_errors_and_passes_ui_errors_through() {
    assert_eq!(config::ErrorToErr(None).msg, "");
    let ui: anyhow::Error = config::ErrInvalidWormValue(None).into();
    assert_eq!(config::ErrorToErr(Some(&ui)).msg, "Invalid WORM value");
    let in_use: anyhow::Error = std::io::Error::new(std::io::ErrorKind::AddrInUse, "x").into();
    assert_eq!(config::ErrorToErr(Some(&in_use)).msg, "Specified port is already in use");
    let denied: anyhow::Error = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "x").into();
    assert_eq!(config::ErrorToErr(Some(&denied)).msg, "Insufficient permissions to use specified port");
    let other: anyhow::Error = std::io::Error::new(std::io::ErrorKind::NotFound, "gone").into();
    assert_eq!(config::ErrorToErr(Some(&other)).msg, "gone");
}

#[test]
fn fmt_error_json_and_pretty() {
    let cause = anyhow::anyhow!("disk full");
    let ui: anyhow::Error = config::ErrUnexpectedError(Some(&cause)).into();
    let json = config::FmtError("Unable to start", Some(&ui), true);
    assert!(json.ends_with(": disk full") && json.starts_with(&config::ErrUnexpectedError(None).msg), "{json}");
    assert_eq!(config::FmtError("x", Some(&anyhow::anyhow!("plain")), true), "plain");
    let pretty = config::FmtError("Unable to start", Some(&ui), false);
    assert!(pretty.contains("Unable to start: ") && pretty.contains("Unexpected error"), "{pretty}");
    assert!(pretty.contains("> "), "the action line: {pretty}");
    let hinted: anyhow::Error = config::ErrInvalidBrowserValue(None).into();
    let pretty = config::FmtError("Bad value", Some(&hinted), false);
    assert!(pretty.contains("HINT:") && pretty.contains("`on` and `off`"), "{pretty}");
    let plain = config::FmtError("Intro", Some(&anyhow::anyhow!("boom")), false);
    assert!(plain.contains("Intro: ") && plain.contains("boom") && plain.ends_with('\n'), "{plain:?}");
    // an error without any text: the intro shows the empty message
    let blank = config::FmtError("Intro", Some(&anyhow::anyhow!("")), false);
    assert!(blank.contains("Intro: "), "{blank:?}");
    // no error at all: the intro alone
    let none = config::FmtError("Intro", None, false);
    assert!(none.contains("Intro: "), "{none:?}");
}

#[test]
fn err_fn_builders() {
    let f = config::newErrFn("msg", "act", "hint");
    let e = f(None);
    assert_eq!((e.msg.as_str(), e.action.as_str(), e.hint.as_str(), e.detail.as_str()), ("msg", "act", "hint", ""));
    let cause = anyhow::anyhow!("why");
    assert_eq!(f(Some(&cause)).detail, "why");
}
