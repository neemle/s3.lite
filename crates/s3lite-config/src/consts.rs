//! The configuration vocabulary shared with the admin API: sub-system names, KV separators, the `enable`/`comment`
//! keys, `SanitizeValue` and `HasSpace`. `s3lite-admin-types` re-exports them, this file is the only definition.
#![warn(unused_must_use)]
#![warn(unused_must_use)]
use s3lite_s3client::set;
pub const SUB_SYSTEM_SEPARATOR: &str = ":";
pub const KV_SEPARATOR: &str = "=";
pub const KV_SPACE_SEPARATOR: &str = " ";
pub(crate) const KV_COMMENT: &str = "#";
pub const KV_NEWLINE: &str = "
";
pub(crate) const KV_DOUBLE_QUOTE: &str = "\"";
pub(crate) const KV_SINGLE_QUOTE: &str = "'";

// Default keys
pub const DEFAULT: &str = "_";
pub const ENABLE_KEY: &str = "enable";
pub(crate) const COMMENT_KEY: &str = "comment";

// Enable values
pub const ENABLE_ON: &str = "on";
pub const ENABLE_OFF: &str = "off";

// Env prefix used for all envs in s3.lite
pub const ENV_PREFIX: &str = "S3LITE_";
pub const ENV_WORD_DELIMITER: &str = "_";


// Top level config sub-system names.
pub(crate) const CREDENTIALS_SUB_SYS: &str = "credentials";
pub(crate) const CACHE_SUB_SYS: &str = "cache";
pub const REGION_SUB_SYS: &str = "region";
pub const SITE_SUB_SYS: &str = "site";
pub const ETCD_SUB_SYS: &str = "etcd";
pub const STORAGE_CLASS_SUB_SYS: &str = "storage_class";
pub const API_SUB_SYS: &str = "api";
pub const COMPRESSION_SUB_SYS: &str = "compression";
pub const LOGGER_WEBHOOK_SUB_SYS: &str = "logger_webhook";
pub const AUDIT_WEBHOOK_SUB_SYS: &str = "audit_webhook";
pub const AUDIT_KAFKA_SUB_SYS: &str = "audit_kafka";
pub const HEAL_SUB_SYS: &str = "heal";
pub const SCANNER_SUB_SYS: &str = "scanner";
pub(crate) const CRAWLER_SUB_SYS: &str = "crawler";
pub const DRIVE_SUB_SYS: &str = "drive";
pub const BATCH_SUB_SYS: &str = "batch";
pub(crate) const ILM_SUBSYS: &str = "ilm";
pub const POLICY_OPA_SUB_SYS: &str = "policy_opa";
pub const POLICY_PLUGIN_SUB_SYS: &str = "policy_plugin";
pub const IDENTITY_OPEN_ID_SUB_SYS: &str = "identity_openid";
pub const IDENTITY_LDAP_SUB_SYS: &str = "identity_ldap";
pub const IDENTITY_TLS_SUB_SYS: &str = "identity_tls";
pub const IDENTITY_PLUGIN_SUB_SYS: &str = "identity_plugin";
pub const NOTIFY_WEBHOOK_SUB_SYS: &str = "notify_webhook";
pub const NOTIFY_AMQP_SUB_SYS: &str = "notify_amqp";
pub const NOTIFY_KAFKA_SUB_SYS: &str = "notify_kafka";
pub const NOTIFY_MQTT_SUB_SYS: &str = "notify_mqtt";
pub const NOTIFY_NATS_SUB_SYS: &str = "notify_nats";
pub const NOTIFY_NSQ_SUB_SYS: &str = "notify_nsq";
pub const NOTIFY_MY_SQL_SUB_SYS: &str = "notify_mysql";
pub const NOTIFY_POSTGRES_SUB_SYS: &str = "notify_postgres";
pub const NOTIFY_ES_SUB_SYS: &str = "notify_elasticsearch";
pub const NOTIFY_REDIS_SUB_SYS: &str = "notify_redis";

// SubSystems - all supported sub-systems
pub static SUB_SYSTEMS: std::sync::LazyLock<set::StringSet> = std::sync::LazyLock::new(|| {
    set::create_string_set(vec![
        CREDENTIALS_SUB_SYS.to_string(),
        CACHE_SUB_SYS.to_string(),
        REGION_SUB_SYS.to_string(),
        SITE_SUB_SYS.to_string(),
        ETCD_SUB_SYS.to_string(),
        STORAGE_CLASS_SUB_SYS.to_string(),
        API_SUB_SYS.to_string(),
        COMPRESSION_SUB_SYS.to_string(),
        LOGGER_WEBHOOK_SUB_SYS.to_string(),
        AUDIT_WEBHOOK_SUB_SYS.to_string(),
        AUDIT_KAFKA_SUB_SYS.to_string(),
        HEAL_SUB_SYS.to_string(),
        SCANNER_SUB_SYS.to_string(),
        CRAWLER_SUB_SYS.to_string(),
        DRIVE_SUB_SYS.to_string(),
        BATCH_SUB_SYS.to_string(),
        ILM_SUBSYS.to_string(),
        POLICY_OPA_SUB_SYS.to_string(),
        POLICY_PLUGIN_SUB_SYS.to_string(),
        IDENTITY_OPEN_ID_SUB_SYS.to_string(),
        IDENTITY_LDAP_SUB_SYS.to_string(),
        IDENTITY_TLS_SUB_SYS.to_string(),
        IDENTITY_PLUGIN_SUB_SYS.to_string(),
        NOTIFY_WEBHOOK_SUB_SYS.to_string(),
        NOTIFY_AMQP_SUB_SYS.to_string(),
        NOTIFY_KAFKA_SUB_SYS.to_string(),
        NOTIFY_MQTT_SUB_SYS.to_string(),
        NOTIFY_NATS_SUB_SYS.to_string(),
        NOTIFY_NSQ_SUB_SYS.to_string(),
        NOTIFY_MY_SQL_SUB_SYS.to_string(),
        NOTIFY_POSTGRES_SUB_SYS.to_string(),
        NOTIFY_ES_SUB_SYS.to_string(),
        NOTIFY_REDIS_SUB_SYS.to_string(),
    ])
});

// SanitizeValue - this function is needed, to trim off single or double quotes, creeping into the values.
pub fn sanitize_value(value: &str) -> String {
    let value = value.trim();
    let value = value.strip_prefix(KV_DOUBLE_QUOTE).unwrap_or(value);
    let value = value.strip_suffix(KV_DOUBLE_QUOTE).unwrap_or(value);
    let value = value.strip_prefix(KV_SINGLE_QUOTE).unwrap_or(value);
    let value = value.strip_suffix(KV_SINGLE_QUOTE).unwrap_or(value);
    value.to_string()
}

// HasSpace - returns if given string has space.
pub fn has_space(text: &str) -> bool {
    text.chars().any(char::is_whitespace)
}
