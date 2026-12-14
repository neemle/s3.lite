use crate::naming::{self, NamingSettings, RootEntry};
use crate::{keys, places, record, uploads};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{
    DeploymentId, DriveFormat, DriveId, DrivePosition, LayoutError, ObjectFile, StoredEntry, StoredNames, SystemPlace,
};

/// The drive layout of the current on-disk form under one naming.
#[derive(Debug, Clone)]
pub struct V1Layout {
    names: StoredNames,
    prefixes: Vec<String>,
}

impl V1Layout {
    /// The layout a server starts with; `drives` holds the names at the root of each drive.
    pub fn select(settings: &NamingSettings<'_>, drives: &[Vec<RootEntry>]) -> Result<Self, LayoutError> {
        settings.names(drives).map(Self::named)
    }

    fn named(names: StoredNames) -> Self {
        let prefixes = naming::prefix_spellings(&names);
        Self { names, prefixes }
    }
}

/// The default naming.
impl Default for V1Layout {
    fn default() -> Self {
        Self::named(naming::default_names())
    }
}

impl LayoutFormat for V1Layout {
    fn names(&self) -> &StoredNames {
        &self.names
    }

    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        self.prefixes
            .iter()
            .find_map(|prefix| metadata_key.strip_prefix(prefix.as_str()))
    }

    fn user_name<'key>(&self, _key: &'key str) -> Option<&'key str> {
        unimplemented!()
    }

    fn drive_id(&self, _id: [u8; 16]) -> DriveId {
        unimplemented!()
    }

    fn deployment_id(&self, _id: [u8; 16]) -> DeploymentId {
        unimplemented!()
    }

    fn check_write_key(&self, _key: &str) -> Result<(), LayoutError> {
        unimplemented!()
    }

    fn decode_format(&self, bytes: &[u8]) -> Result<DriveFormat, LayoutError> {
        record::decode(bytes)
    }

    fn encode_format(&self, format: &DriveFormat) -> Result<Vec<u8>, LayoutError> {
        record::encode(format)
    }

    fn position(&self, format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
        record::position(format)
    }

    fn system_path(&self, place: SystemPlace) -> String {
        places::system_path(&self.names.system_directory, place)
    }

    fn stored_name(&self, key: &str) -> Result<String, LayoutError> {
        keys::stored_name(key)
    }

    fn object_key(&self, stored_name: &str) -> String {
        keys::object_key(stored_name)
    }

    fn object_directory(&self, bucket: &str, key: &str) -> Result<String, LayoutError> {
        keys::object_directory(bucket, key)
    }

    fn file_path(&self, directory: &str, file: ObjectFile) -> Result<String, LayoutError> {
        places::file_path(directory, file)
    }

    fn entry(&self, name: &str) -> StoredEntry {
        places::entry(name)
    }

    fn part_number(&self, name: &str) -> Option<u32> {
        places::part_number(name)
    }

    fn upload_name(&self, upload: [u8; 16], started_ns: u64) -> String {
        uploads::name(upload, started_ns)
    }

    fn upload_started_ns(&self, upload_name: &str) -> Option<u64> {
        uploads::started_ns(upload_name)
    }

    fn upload_directory(&self, bucket: &str, key: &str, upload_name: &str) -> Result<String, LayoutError> {
        let below = uploads::below_multipart(bucket, key, upload_name)?;
        Ok(format!("{}/{below}", self.system_path(SystemPlace::Multipart)))
    }

    fn upload_id(&self, deployment: &DeploymentId, upload_name: &str) -> Result<String, LayoutError> {
        uploads::client_id(deployment.bytes, upload_name)
    }

    fn upload_of(&self, upload_id: &str) -> Result<String, LayoutError> {
        uploads::name_of(upload_id)
    }
}
