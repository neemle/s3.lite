//! PORT OF go-src/internal/bucket/replication/destination.go (136 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::pkg::wildcard;

/// DestinationARNPrefix - destination ARN prefix as per AWS S3 specification.
pub(crate) const DESTINATION_ARN_PREFIX: &str = "arn:aws:s3:::";

/// DestinationARNSrvPrefix - destination ARN prefix for s3.lite.
pub(crate) const DESTINATION_ARN_SRV_PREFIX: &str = "arn:minio:replication:";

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
        self.bucket != "" || !self.is_valid_storage_class()
    }

    pub fn string(&self) -> String {
        self.arn.clone()
    }

    /// LegacyArn returns true if arn format has prefix "arn:aws:s3:::" which was
    /// used prior to multi-destination
    pub fn legacy_arn(&self) -> bool {
        self.arn.starts_with(DESTINATION_ARN_PREFIX)
    }

    /// TargetArn returns true if arn format has prefix  "arn:minio:replication:::"
    /// used for multi-destination targets
    pub fn target_arn(&self) -> bool {
        self.arn.starts_with(DESTINATION_ARN_SRV_PREFIX)
    }

    /// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, xml_str: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let dest: PlainDestination = quick_xml::de::from_str(xml_str)?;
        *self = Destination::from_sub(dest)?;
        Ok(())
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

/// MarshalXML - encodes to XML data.
impl Serialize for Destination {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let destination = self;
        let n = if destination.storage_class != "" { 2 } else { 1 };
        let mut state = ser.serialize_struct("Destination", n)?;
        state.serialize_field("Bucket", &destination.string())?;
        if destination.storage_class != "" {
            state.serialize_field("StorageClass", &destination.storage_class)?;
        }
        state.end()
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
    if !text.starts_with(DESTINATION_ARN_PREFIX) && !text.starts_with(DESTINATION_ARN_SRV_PREFIX) {
        return Err(errorf(format!("invalid destination '{}'", text)));
    }

    let bucket_name = text.strip_prefix(DESTINATION_ARN_PREFIX).unwrap_or(text);

    Ok(Destination {
        bucket: bucket_name.to_string(),
        arn: text.to_string(),
        ..Default::default()
    })
}
