//! The part of the admin wire constants that the configuration model consumes: sub-system names, KV separators, the
//! `enable`/`comment` keys, `SanitizeValue` and `HasSpace`. Private on purpose: the public names are the
//! `config::Default`, `config::SubSystems`, ... items that re-export them. The values are the contract with `mc admin
//! config`; a root test (`tests/config_madmin_parity.rs`) pins every one of them against `s3lite-madmin`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use s3lite_s3client::set;
pub(crate) const SubSystemSeparator: &str = ":";
pub(crate) const KvSeparator: &str = "=";
pub(crate) const KvSpaceSeparator: &str = " ";
pub(crate) const KvComment: &str = "#";
pub(crate) const KvNewline: &str = "
";
pub(crate) const KvDoubleQuote: &str = "\"";
pub(crate) const KvSingleQuote: &str = "'";

// Default keys
pub(crate) const Default: &str = "_";
pub(crate) const EnableKey: &str = "enable";
pub(crate) const CommentKey: &str = "comment";

// Enable values
pub(crate) const EnableOn: &str = "on";
pub(crate) const EnableOff: &str = "off";

// Env prefix used for all envs in s3.lite
pub(crate) const EnvPrefix: &str = "S3LITE_";
pub(crate) const EnvWordDelimiter: &str = "_";

// ConfigApplied headers
pub(crate) const ConfigAppliedHeader: &str = "x-minio-config-applied";
pub(crate) const ConfigAppliedTrue: &str = "true";

// Top level config sub-system names.
pub(crate) const CredentialsSubSys: &str = "credentials";
pub(crate) const CacheSubSys: &str = "cache";
pub(crate) const RegionSubSys: &str = "region";
pub(crate) const SiteSubSys: &str = "site";
pub(crate) const EtcdSubSys: &str = "etcd";
pub(crate) const StorageClassSubSys: &str = "storage_class";
pub(crate) const APISubSys: &str = "api";
pub(crate) const CompressionSubSys: &str = "compression";
pub(crate) const LoggerWebhookSubSys: &str = "logger_webhook";
pub(crate) const AuditWebhookSubSys: &str = "audit_webhook";
pub(crate) const AuditKafkaSubSys: &str = "audit_kafka";
pub(crate) const HealSubSys: &str = "heal";
pub(crate) const ScannerSubSys: &str = "scanner";
pub(crate) const CrawlerSubSys: &str = "crawler";
pub(crate) const SubnetSubSys: &str = "subnet";
pub(crate) const CallhomeSubSys: &str = "callhome";
pub(crate) const DriveSubSys: &str = "drive";
pub(crate) const BatchSubSys: &str = "batch";
pub(crate) const BrowserSubSys: &str = "browser";
pub(crate) const ILMSubsys: &str = "ilm";
pub(crate) const PolicyOPASubSys: &str = "policy_opa";
pub(crate) const PolicyPluginSubSys: &str = "policy_plugin";
pub(crate) const IdentityOpenIDSubSys: &str = "identity_openid";
pub(crate) const IdentityLDAPSubSys: &str = "identity_ldap";
pub(crate) const IdentityTLSSubSys: &str = "identity_tls";
pub(crate) const IdentityPluginSubSys: &str = "identity_plugin";
pub(crate) const NotifyWebhookSubSys: &str = "notify_webhook";
pub(crate) const NotifyAMQPSubSys: &str = "notify_amqp";
pub(crate) const NotifyKafkaSubSys: &str = "notify_kafka";
pub(crate) const NotifyMQTTSubSys: &str = "notify_mqtt";
pub(crate) const NotifyNATSSubSys: &str = "notify_nats";
pub(crate) const NotifyNSQSubSys: &str = "notify_nsq";
pub(crate) const NotifyMySQLSubSys: &str = "notify_mysql";
pub(crate) const NotifyPostgresSubSys: &str = "notify_postgres";
pub(crate) const NotifyESSubSys: &str = "notify_elasticsearch";
pub(crate) const NotifyRedisSubSys: &str = "notify_redis";
pub(crate) const LambdaWebhookSubSys: &str = "lambda_webhook";

// SubSystems - all supported sub-systems
pub(crate) static SubSystems: once_cell::sync::Lazy<set::StringSet> = once_cell::sync::Lazy::new(|| {
    set::CreateStringSet(vec![
        CredentialsSubSys.to_string(),
        CacheSubSys.to_string(),
        RegionSubSys.to_string(),
        SiteSubSys.to_string(),
        EtcdSubSys.to_string(),
        StorageClassSubSys.to_string(),
        APISubSys.to_string(),
        CompressionSubSys.to_string(),
        LoggerWebhookSubSys.to_string(),
        AuditWebhookSubSys.to_string(),
        AuditKafkaSubSys.to_string(),
        HealSubSys.to_string(),
        ScannerSubSys.to_string(),
        CrawlerSubSys.to_string(),
        SubnetSubSys.to_string(),
        CallhomeSubSys.to_string(),
        DriveSubSys.to_string(),
        BatchSubSys.to_string(),
        BrowserSubSys.to_string(),
        ILMSubsys.to_string(),
        PolicyOPASubSys.to_string(),
        PolicyPluginSubSys.to_string(),
        IdentityOpenIDSubSys.to_string(),
        IdentityLDAPSubSys.to_string(),
        IdentityTLSSubSys.to_string(),
        IdentityPluginSubSys.to_string(),
        NotifyWebhookSubSys.to_string(),
        NotifyAMQPSubSys.to_string(),
        NotifyKafkaSubSys.to_string(),
        NotifyMQTTSubSys.to_string(),
        NotifyNATSSubSys.to_string(),
        NotifyNSQSubSys.to_string(),
        NotifyMySQLSubSys.to_string(),
        NotifyPostgresSubSys.to_string(),
        NotifyESSubSys.to_string(),
        NotifyRedisSubSys.to_string(),
        LambdaWebhookSubSys.to_string(),
    ])
});

// SanitizeValue - this function is needed, to trim off single or double quotes, creeping into the values.
pub(crate) fn SanitizeValue(v: &str) -> String {
    let v = v.trim();
    let v = v.strip_prefix(KvDoubleQuote).unwrap_or(v);
    let v = v.strip_suffix(KvDoubleQuote).unwrap_or(v);
    let v = v.strip_prefix(KvSingleQuote).unwrap_or(v);
    let v = v.strip_suffix(KvSingleQuote).unwrap_or(v);
    v.to_string()
}

// HasSpace - returns if given string has space.
pub(crate) fn HasSpace(s: &str) -> bool {
    s.chars().any(|r| r.is_whitespace())
}
