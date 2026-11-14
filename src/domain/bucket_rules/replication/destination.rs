//! PORT OF go-src/internal/bucket/replication/destination.go (136 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::pkg::wildcard;

/// DestinationARNPrefix - destination ARN prefix as per AWS S3 specification.
pub const DestinationARNPrefix: &str = "arn:aws:s3:::";

/// DestinationARNSrvPrefix - destination ARN prefix for s3.lite.
pub const DestinationARNMinIOPrefix: &str = "arn:minio:replication:";

/// Destination - destination in ReplicationConfiguration.
// XMLName `xml:"Destination" json:"Destination"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Destination {
    pub Bucket: String,
    pub StorageClass: String,
    pub ARN: String,
    // EncryptionConfiguration TODO: not needed for s3.lite
}

/// type destination Destination (sub-type without the custom (de)serializers)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct destination {
    #[serde(rename = "Bucket", default)]
    pub Bucket: String,
    #[serde(rename = "StorageClass", default)]
    pub StorageClass: String,
    #[serde(skip)]
    pub ARN: String,
}

impl Destination {
    pub fn isValidStorageClass(&self) -> bool {
        let d = self;
        if d.StorageClass == "" {
            return true;
        }
        d.StorageClass == "STANDARD" || d.StorageClass == "REDUCED_REDUNDANCY"
    }

    /// IsValid - checks whether Destination is valid or not.
    pub fn IsValid(&self) -> bool {
        self.Bucket != "" || !self.isValidStorageClass()
    }

    pub fn String(&self) -> String {
        self.ARN.clone()
    }

    /// LegacyArn returns true if arn format has prefix "arn:aws:s3:::" which was
    /// used prior to multi-destination
    pub fn LegacyArn(&self) -> bool {
        self.ARN.starts_with(DestinationARNPrefix)
    }

    /// TargetArn returns true if arn format has prefix  "arn:minio:replication:::"
    /// used for multi-destination targets
    pub fn TargetArn(&self) -> bool {
        self.ARN.starts_with(DestinationARNMinIOPrefix)
    }

    /// UnmarshalXML - decodes XML data.
    pub fn UnmarshalXML(&mut self, xmlStr: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let dest: destination = quick_xml::de::from_str(xmlStr)?;
        *self = Destination::fromSub(dest)?;
        Ok(())
    }

    fn fromSub(dest: destination) -> Result<Destination> {
        let mut parsedDest = parseDestination(&dest.Bucket)?;
        if dest.StorageClass != "" {
            match dest.StorageClass.as_str() {
                "STANDARD" | "REDUCED_REDUNDANCY" => {}
                _ => return Err(anyhow!("unknown storage class {}", dest.StorageClass)),
            }
        }
        parsedDest.StorageClass = dest.StorageClass;
        Ok(parsedDest)
    }

    /// Validate - validates Resource is for given bucket or not.
    pub fn Validate(&self, bucketName: &str) -> Result<()> {
        let d = self;
        if !d.IsValid() {
            return Err(Errorf("invalid destination".to_string()));
        }

        if !wildcard::Match(&d.Bucket, bucketName) {
            return Err(Errorf("bucket name does not match".to_string()));
        }
        Ok(())
    }
}

impl std::fmt::Display for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.ARN)
    }
}

/// MarshalXML - encodes to XML data.
impl Serialize for Destination {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let d = self;
        let n = if d.StorageClass != "" { 2 } else { 1 };
        let mut st = ser.serialize_struct("Destination", n)?;
        st.serialize_field("Bucket", &d.String())?;
        if d.StorageClass != "" {
            st.serialize_field("StorageClass", &d.StorageClass)?;
        }
        st.end()
    }
}

impl<'de> Deserialize<'de> for Destination {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let dest = destination::deserialize(de)?;
        Destination::fromSub(dest).map_err(serde::de::Error::custom)
    }
}

/// parseDestination - parses string to Destination.
pub fn parseDestination(s: &str) -> Result<Destination> {
    if !s.starts_with(DestinationARNPrefix) && !s.starts_with(DestinationARNMinIOPrefix) {
        return Err(Errorf(format!("invalid destination '{}'", s)));
    }

    let bucketName = s.strip_prefix(DestinationARNPrefix).unwrap_or(s);

    Ok(Destination {
        Bucket: bucketName.to_string(),
        ARN: s.to_string(),
        ..Default::default()
    })
}
