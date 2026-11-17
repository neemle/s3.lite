//! madmin-go shim: config constants (config-commands / constants)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use chrono::{DateTime, Utc};

// Constant separators
pub const SubSystemSeparator: &str = ":";
pub const KvSeparator: &str = "=";
pub const KvSpaceSeparator: &str = " ";
pub const KvComment: &str = "#";
pub const KvNewline: &str = "
";
pub const KvDoubleQuote: &str = "\"";
pub const KvSingleQuote: &str = "'";

// Default keys
pub const Default: &str = "_";
pub const EnableKey: &str = "enable";
pub const CommentKey: &str = "comment";

// Enable values
pub const EnableOn: &str = "on";
pub const EnableOff: &str = "off";

// Env prefix used for all envs in s3.lite
pub const EnvPrefix: &str = "S3LITE_";
pub const EnvWordDelimiter: &str = "_";

// ConfigApplied headers
pub const ConfigAppliedHeader: &str = "x-minio-config-applied";
pub const ConfigAppliedTrue: &str = "true";

// Top level config sub-system names.
pub const CredentialsSubSys: &str = "credentials";
pub const CacheSubSys: &str = "cache";
pub const RegionSubSys: &str = "region";
pub const SiteSubSys: &str = "site";
pub const EtcdSubSys: &str = "etcd";
pub const StorageClassSubSys: &str = "storage_class";
pub const APISubSys: &str = "api";
pub const CompressionSubSys: &str = "compression";
pub const LoggerWebhookSubSys: &str = "logger_webhook";
pub const AuditWebhookSubSys: &str = "audit_webhook";
pub const AuditKafkaSubSys: &str = "audit_kafka";
pub const HealSubSys: &str = "heal";
pub const ScannerSubSys: &str = "scanner";
pub const CrawlerSubSys: &str = "crawler";
pub const SubnetSubSys: &str = "subnet";
pub const CallhomeSubSys: &str = "callhome";
pub const DriveSubSys: &str = "drive";
pub const BatchSubSys: &str = "batch";
pub const BrowserSubSys: &str = "browser";
pub const ILMSubsys: &str = "ilm";
pub const PolicyOPASubSys: &str = "policy_opa";
pub const PolicyPluginSubSys: &str = "policy_plugin";
pub const IdentityOpenIDSubSys: &str = "identity_openid";
pub const IdentityLDAPSubSys: &str = "identity_ldap";
pub const IdentityTLSSubSys: &str = "identity_tls";
pub const IdentityPluginSubSys: &str = "identity_plugin";
pub const NotifyWebhookSubSys: &str = "notify_webhook";
pub const NotifyAMQPSubSys: &str = "notify_amqp";
pub const NotifyKafkaSubSys: &str = "notify_kafka";
pub const NotifyMQTTSubSys: &str = "notify_mqtt";
pub const NotifyNATSSubSys: &str = "notify_nats";
pub const NotifyNSQSubSys: &str = "notify_nsq";
pub const NotifyMySQLSubSys: &str = "notify_mysql";
pub const NotifyPostgresSubSys: &str = "notify_postgres";
pub const NotifyESSubSys: &str = "notify_elasticsearch";
pub const NotifyRedisSubSys: &str = "notify_redis";
pub const LambdaWebhookSubSys: &str = "lambda_webhook";

// SubSystems - all supported sub-systems
pub static SubSystems: once_cell::sync::Lazy<crate::pkg::set::StringSet> = once_cell::sync::Lazy::new(|| {
    crate::pkg::set::CreateStringSet(vec![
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
pub fn SanitizeValue(v: &str) -> String {
    let v = v.trim();
    let v = v.strip_prefix(KvDoubleQuote).unwrap_or(v);
    let v = v.strip_suffix(KvDoubleQuote).unwrap_or(v);
    let v = v.strip_prefix(KvSingleQuote).unwrap_or(v);
    let v = v.strip_suffix(KvSingleQuote).unwrap_or(v);
    v.to_string()
}

// HasSpace - returns if given string has space.
pub fn HasSpace(s: &str) -> bool {
    s.chars().any(|r| r.is_whitespace())
}

// ConfigHistoryEntry - captures a single history entry of the server config.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigHistoryEntry {
    #[serde(rename = "restoreId", default)]
    pub RestoreID: String,
    #[serde(rename = "createTime", default)]
    pub CreateTime: Timestamp,
    #[serde(rename = "data", default)]
    pub Data: String,
}

// CreateTimeFormatted returns the creation time formatted like Go's Time.Format(http.TimeFormat)-ish RFC3339.
impl ConfigHistoryEntry {
    pub fn CreateTimeString(&self) -> String {
        self.CreateTime.to_rfc3339()
    }
}
