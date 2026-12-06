//! PORT OF go-src/internal/bucket/replication/destination.go (136 lines)
#![warn(unused_must_use)]
use crate::domain::bucket_rules::replication::error::errorf;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

use crate::pkg::wildcard;

/// DestinationARNPrefix - destination ARN prefix as per AWS S3 specification.
pub(crate) const DESTINATION_ARN_PREFIX: &str = "arn:aws:s3:::";

/// DestinationARNSrvPrefix - destination ARN prefix for s3.lite.
pub(crate) static DESTINATION_ARN_SRV_PREFIX: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!("{}replication:", s3lite_kernel::domain::kernel::vendor::active().arn_prefix()));

/// Destination - destination in ReplicationConfiguration.
// XMLName `xml:"Destination" json:"Destination"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Destination {
    pub bucket: String,
    pub storage_class: String,
    pub arn: String,
    // EncryptionConfiguration TODO: not needed for s3.lite
}

/// type destination Destination (sub-type without the custom (de)serializers)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "destination")]
struct PlainDestination {
    #[serde(rename = "Bucket", default)]
    pub bucket: String,
    #[serde(rename = "StorageClass", default)]
    pub storage_class: String,
}

impl Destination {
    pub(crate) fn is_valid_storage_class(&self) -> bool {
        let destination = self;
        if destination.storage_class == "" {
            return true;
        }
        destination.storage_class == "STANDARD" || destination.storage_class == "REDUCED_REDUNDANCY"
    }

    /// IsValid - checks whether Destination is valid or not.
    pub fn is_valid(&self) -> bool {
        !self.bucket.is_empty() && self.is_valid_storage_class()
    }

    pub fn string(&self) -> String {
        self.arn.clone()
    }

    /// TargetArn returns true if arn format has prefix  "arn:minio:replication:::"
    /// used for multi-destination targets
    pub(crate) fn target_arn(&self) -> bool {
        self.arn.starts_with(DESTINATION_ARN_SRV_PREFIX.as_str())
    }

    fn from_sub(dest: PlainDestination) -> Result<Destination> {
        let mut parsed_dest = parse_destination(&dest.bucket)?;
        if dest.storage_class != "" {
            match dest.storage_class.as_str() {
                "STANDARD" | "REDUCED_REDUNDANCY" => {}
                _ => return Err(anyhow!("unknown storage class {}", dest.storage_class)),
            }
        }
        parsed_dest.storage_class = dest.storage_class;
        Ok(parsed_dest)
    }

    /// Validate - validates Resource is for given bucket or not.
    pub fn ensure_valid(&self, bucket_name: &str) -> Result<()> {
        let destination = self;
        if !destination.is_valid() {
            return Err(errorf("invalid destination".to_string()));
        }

        if !wildcard::match_(&destination.bucket, bucket_name) {
            return Err(errorf("bucket name does not match".to_string()));
        }
        Ok(())
    }
}

impl std::fmt::Display for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.arn)
    }
}

/// The XML form of a destination: the ARN as the bucket, and the storage class when there is one.
#[derive(Serialize)]
#[serde(rename = "Destination")]
struct DestinationXml {
    #[serde(rename = "Bucket")]
    bucket: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    storage_class: String,
}

/// MarshalXML - encodes to XML data.
impl Serialize for Destination {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        DestinationXml { bucket: self.string(), storage_class: self.storage_class.clone() }.serialize(ser)
    }
}

impl<'de> Deserialize<'de> for Destination {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let dest = PlainDestination::deserialize(de)?;
        Destination::from_sub(dest).map_err(serde::de::Error::custom)
    }
}

/// parseDestination - parses string to Destination.
pub(crate) fn parse_destination(text: &str) -> Result<Destination> {
    if !text.starts_with(DESTINATION_ARN_PREFIX) && !text.starts_with(DESTINATION_ARN_SRV_PREFIX.as_str()) {
        return Err(errorf(format!("invalid destination '{}'", text)));
    }

    let bucket_name = text.strip_prefix(DESTINATION_ARN_PREFIX).unwrap_or(text);

    Ok(Destination {
        bucket: bucket_name.to_string(),
        arn: text.to_string(),
        ..Default::default()
    })
}

#[cfg(test)]
#[path = "destination_validation_tests.rs"]
mod destination_validation_tests;
