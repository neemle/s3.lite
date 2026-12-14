use crate::naming::NamingSettings;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{
    DeploymentId, DriveFormat, DrivePosition, LayoutError, ObjectFile, StoredEntry, StoredNames, SystemPlace,
};

#[derive(Debug, Clone)]
pub struct V1Layout;

impl V1Layout {
    pub fn select(_settings: &NamingSettings<'_>, _drives: &[Vec<String>]) -> Result<Self, LayoutError> {
        unimplemented!()
    }
}

impl Default for V1Layout {
    fn default() -> Self {
        unimplemented!()
    }
}

impl LayoutFormat for V1Layout {
    fn names(&self) -> &StoredNames {
        unimplemented!()
    }

    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        unimplemented!()
    }

    fn decode_format(&self, record: &[u8]) -> Result<DriveFormat, LayoutError> {
        unimplemented!()
    }

    fn encode_format(&self, format: &DriveFormat) -> Result<Vec<u8>, LayoutError> {
        unimplemented!()
    }

    fn position(&self, format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
        unimplemented!()
    }

    fn system_path(&self, place: SystemPlace) -> String {
        unimplemented!()
    }

    fn stored_name(&self, key: &str) -> Result<String, LayoutError> {
        unimplemented!()
    }

    fn object_key(&self, stored_name: &str) -> String {
        unimplemented!()
    }

    fn object_directory(&self, bucket: &str, key: &str) -> Result<String, LayoutError> {
        unimplemented!()
    }

    fn file_path(&self, directory: &str, file: ObjectFile) -> Result<String, LayoutError> {
        unimplemented!()
    }

    fn entry(&self, name: &str) -> StoredEntry {
        unimplemented!()
    }

    fn part_number(&self, name: &str) -> Option<u32> {
        unimplemented!()
    }

    fn upload_name(&self, upload: [u8; 16], started_ns: u64) -> String {
        unimplemented!()
    }

    fn upload_started_ns(&self, upload_name: &str) -> Option<u64> {
        unimplemented!()
    }

    fn upload_directory(&self, bucket: &str, key: &str, upload_name: &str) -> Result<String, LayoutError> {
        unimplemented!()
    }

    fn upload_id(&self, deployment: DeploymentId, upload_name: &str) -> Result<String, LayoutError> {
        unimplemented!()
    }

    fn upload_of(&self, upload_id: &str) -> Result<String, LayoutError> {
        unimplemented!()
    }
}
