//! `s3lite-config` ranks before `s3lite-madmin` and `s3lite-auth` and so keeps private copies of the constants it reads
//! from them (sub-system names, KV separators, the default root credential). This test pins every copy against the
//! original, so the two can never drift apart.
use s3lite_api::internal::config as cfg;
use s3lite_madmin as m;

#[test]
fn separators_keys_and_prefixes_match_madmin() {
    assert_eq!(cfg::SubSystemSeparator, m::SubSystemSeparator);
    assert_eq!(cfg::KvSeparator, m::KvSeparator);
    assert_eq!(cfg::KvSpaceSeparator, m::KvSpaceSeparator);
    assert_eq!(cfg::KvComment, m::KvComment);
    assert_eq!(cfg::KvNewline, m::KvNewline);
    assert_eq!(cfg::KvDoubleQuote, m::KvDoubleQuote);
    assert_eq!(cfg::KvSingleQuote, m::KvSingleQuote);
    assert_eq!(cfg::Default, m::Default);
    assert_eq!(cfg::Enable, m::EnableKey);
    assert_eq!(cfg::Comment, m::CommentKey);
    assert_eq!(cfg::EnableOn, m::EnableOn);
    assert_eq!(cfg::EnableOff, m::EnableOff);
    assert_eq!(cfg::EnvPrefix, m::EnvPrefix);
    assert_eq!(cfg::EnvWordDelimiter, m::EnvWordDelimiter);
}

#[test]
fn sub_system_names_match_madmin() {
    let pairs = [
        (cfg::PolicyOPASubSys, m::PolicyOPASubSys),
        (cfg::PolicyPluginSubSys, m::PolicyPluginSubSys),
        (cfg::IdentityOpenIDSubSys, m::IdentityOpenIDSubSys),
        (cfg::IdentityLDAPSubSys, m::IdentityLDAPSubSys),
        (cfg::IdentityTLSSubSys, m::IdentityTLSSubSys),
        (cfg::IdentityPluginSubSys, m::IdentityPluginSubSys),
        (cfg::SiteSubSys, m::SiteSubSys),
        (cfg::RegionSubSys, m::RegionSubSys),
        (cfg::EtcdSubSys, m::EtcdSubSys),
        (cfg::StorageClassSubSys, m::StorageClassSubSys),
        (cfg::APISubSys, m::APISubSys),
        (cfg::CompressionSubSys, m::CompressionSubSys),
        (cfg::LoggerWebhookSubSys, m::LoggerWebhookSubSys),
        (cfg::AuditWebhookSubSys, m::AuditWebhookSubSys),
        (cfg::AuditKafkaSubSys, m::AuditKafkaSubSys),
        (cfg::HealSubSys, m::HealSubSys),
        (cfg::ScannerSubSys, m::ScannerSubSys),
        (cfg::CrawlerSubSys, m::CrawlerSubSys),
        (cfg::SubnetSubSys, m::SubnetSubSys),
        (cfg::CallhomeSubSys, m::CallhomeSubSys),
        (cfg::DriveSubSys, m::DriveSubSys),
        (cfg::BatchSubSys, m::BatchSubSys),
        (cfg::BrowserSubSys, m::BrowserSubSys),
        (cfg::ILMSubSys, m::ILMSubsys),
        (cfg::NotifyKafkaSubSys, m::NotifyKafkaSubSys),
        (cfg::NotifyMQTTSubSys, m::NotifyMQTTSubSys),
        (cfg::NotifyMySQLSubSys, m::NotifyMySQLSubSys),
        (cfg::NotifyNATSSubSys, m::NotifyNATSSubSys),
        (cfg::NotifyNSQSubSys, m::NotifyNSQSubSys),
        (cfg::NotifyESSubSys, m::NotifyESSubSys),
        (cfg::NotifyAMQPSubSys, m::NotifyAMQPSubSys),
        (cfg::NotifyPostgresSubSys, m::NotifyPostgresSubSys),
        (cfg::NotifyRedisSubSys, m::NotifyRedisSubSys),
        (cfg::NotifyWebhookSubSys, m::NotifyWebhookSubSys),
        (cfg::LambdaWebhookSubSys, m::LambdaWebhookSubSys),
    ];
    for (mine, theirs) in pairs {
        assert_eq!(mine, theirs);
    }
    assert_eq!(cfg::SubSystems.ToSlice(), m::SubSystems.ToSlice(), "the full list of sub-systems, in order");
}

#[test]
fn value_helpers_behave_like_madmin() {
    // KV::String quotes values with white space (madmin::HasSpace)
    for v in ["plain", "two words", "tab	here", "", " lead", "trail "] {
        let kv = cfg::KV { Key: "k".into(), Value: v.into(), ..Default::default() };
        assert_eq!(kv.String().ends_with('"'), m::HasSpace(v), "{v:?}");
    }
    // SetKVS strips surrounding quotes (madmin::SanitizeValue)
    cfg::RegisterDefaultKVS(std::collections::HashMap::from([("site".to_string(), cfg::DefaultSiteKVS.clone())]));
    let defaults = cfg::DefaultKVS.read().clone();
    for v in ["\"abc\"", "'abc'", "abc", "\"'both'\"", "'\"both\"'"] {
        let mut c = cfg::New();
        c.SetKVS(&format!("site name={v}"), &defaults).unwrap();
        assert_eq!(c.kv("site", "_").Get("name"), m::SanitizeValue(v), "{v:?}");
    }
}

#[test]
fn default_credentials_match_auth() {
    let c = &cfg::DefaultCredentialKVS;
    assert_eq!(c.Get("access_key"), s3lite_api::internal::auth::DefaultAccessKey);
    assert_eq!(c.Get("secret_key"), s3lite_api::internal::auth::DefaultSecretKey);
}
