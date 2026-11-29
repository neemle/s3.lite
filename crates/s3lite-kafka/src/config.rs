//! The settings of a producer, independent of the `rskafka` types.
use std::time::Duration;

/// SASL mechanism of the `sasl_mechanism` setting (`PLAIN` unless SCRAM is asked for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaslMechanism {
    #[default]
    Plain,
    ScramSha256,
    ScramSha512,
}

impl SaslMechanism {
    /// `sha256` / `sha512` select SCRAM, everything else is PLAIN.
    pub fn from_setting(text: &str) -> SaslMechanism {
        match text.to_lowercase().as_str() {
            "sha512" => SaslMechanism::ScramSha512,
            "sha256" => SaslMechanism::ScramSha256,
            _ => SaslMechanism::Plain,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SaslConfig {
    pub mechanism: SaslMechanism,
    pub username: String,
    pub password: String,
}

/// Producer compression (`none` / `gzip` / `snappy` / `lz4` / `zstd`); the level setting has no effect with rskafka.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compression {
    #[default]
    None,
    Gzip,
    Snappy,
    Lz4,
    Zstd,
}

impl Compression {
    pub fn from_setting(text: &str) -> Option<Compression> {
        Some(match text.to_lowercase().as_str() {
            "none" => Compression::None,
            "gzip" => Compression::Gzip,
            "snappy" => Compression::Snappy,
            "lz4" => Compression::Lz4,
            "zstd" => Compression::Zstd,
            _ => return None,
        })
    }
}

/// TLS client settings: server verification (system roots, or `root_cas_pem`) and an optional client certificate.
#[derive(Debug, Clone, Default)]
pub struct TlsSettings {
    pub skip_verify: bool,
    pub root_cas_pem: Option<Vec<u8>>,
    pub client_cert_file: String,
    pub client_key_file: String,
}

#[derive(Debug, Clone)]
pub struct KafkaConfig {
    pub brokers: Vec<String>,
    pub tls: Option<TlsSettings>,
    pub sasl: Option<SaslConfig>,
    pub compression: Compression,
    /// How long a bootstrap or a produce request may be retried before it fails.
    pub deadline: Duration,
}

impl KafkaConfig {
    pub fn new(brokers: Vec<String>) -> KafkaConfig {
        KafkaConfig { brokers, tls: None, sasl: None, compression: Compression::None, deadline: Duration::from_secs(10) }
    }
}

/// The `version` setting (`major.minor.patch[.build]`) is only validated: the producer negotiates the protocol versions with
/// the broker.
pub fn validate_version(text: &str) -> crate::Result<()> {
    let parts: Vec<&str> = text.split('.').collect();
    let digits = |part: &&str| !part.is_empty() && part.chars().all(|character| character.is_ascii_digit());
    if (parts.len() != 3 && parts.len() != 4) || !parts.iter().all(digits) {
        return Err(crate::KafkaError::Config(format!("invalid version `{text}`")));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
