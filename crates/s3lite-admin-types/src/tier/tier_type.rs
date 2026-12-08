use s3lite_kernel::domain::kernel::vendor;
use serde::{Deserialize, Serialize};
use crate::tier::constants::{AZURE, GCS, S3, SRV, UNSUPPORTED};

// ---------------------------------------------------------------------------
// TierType
// ---------------------------------------------------------------------------

/// TierType enumerates different remote tier backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TierType(pub i32);

impl Default for TierType {
    fn default() -> Self {
        UNSUPPORTED
    }
}

impl TierType {
/// String returns the name of tt's remote tier backend.
    pub fn string(&self) -> String {
        match *self {
            S3 => "s3".to_string(),
            AZURE => "azure".to_string(),
            GCS => "gcs".to_string(),
            SRV => vendor::active().name().to_string(),
            _ => "unsupported".to_string(),
        }
    }

/// NewTierType creates a TierType from its name (Go: ParseTierType-ish switch in UnmarshalJSON).
    pub fn from_name(name: &str) -> TierType {
        let vendor = vendor::active();
        match name {
            "s3" | "S3" => S3,
            "azure" | "Azure" => AZURE,
            "gcs" | "GCS" => GCS,
            own if own == vendor.name() || own == vendor.brand() => SRV,
            _ => UNSUPPORTED,
        }
    }
}

impl std::fmt::Display for TierType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

impl Serialize for TierType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for TierType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(TierType::from_name(&text))
    }
}
