//! The settings of the Kafka log target that are interpreted here: the SASL mechanism name and the version string.
use crate::prelude::*;
use s3lite_kafka::SaslMechanism;

/// `sasl_mechanism`: `sha256` / `sha512` select SCRAM, anything else is PLAIN.
pub fn sasl_mechanism(setting: &str) -> SaslMechanism {
    SaslMechanism::from_setting(setting)
}

/// The `version` setting is only validated (`major.minor.patch[.build]`): the producer negotiates the protocol versions
/// with the broker.
pub fn validate_kafka_version(text: &str) -> Result<()> {
    let parts: Vec<&str> = text.split('.').collect();
    let digits = |part: &&str| !part.is_empty() && part.chars().all(|character| character.is_ascii_digit());
    if (parts.len() != 3 && parts.len() != 4) || !parts.iter().all(digits) {
        return Err(anyhow!("invalid version `{text}`"));
    }
    Ok(())
}
