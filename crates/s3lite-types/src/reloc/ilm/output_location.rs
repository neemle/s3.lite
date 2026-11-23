use serde::Deserialize;
use crate::reloc::ilm::S3Location;

// OutputLocation specifies bucket where object needs to be restored
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OutputLocation {
    #[serde(rename = "S3", default)]
    pub s3: S3Location,
}

impl OutputLocation {
// IsEmpty returns true if output location not specified.
    pub fn is_blank(&self) -> bool {
        self.s3.bucket_name == ""
    }
}
