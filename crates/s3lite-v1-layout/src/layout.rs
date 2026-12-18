use crate::naming::{self, NamingSettings, RootEntry};
use crate::{keys, places, prefixes, record, uploads, uuid_text};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{
    DeploymentId, DriveFormat, DriveId, DrivePosition, LayoutError, ObjectFile, StoredEntry, StoredNames, SystemPlace,
};

/// The drive layout of the current on-disk form under one naming.
#[derive(Debug, Clone)]
pub struct V1Layout {
    names: StoredNames,
}

impl V1Layout {
    /// The layout a server starts with; `drives` holds the entries at the root of each drive.
    pub fn select(settings: &NamingSettings<'_>, drives: &[Vec<RootEntry>]) -> Result<Self, LayoutError> {
        settings.names(drives).map(|names| Self { names })
    }

    /// Which drive holds the system directory of another product, and which directory: what a refusal of
    /// [`V1Layout::select`] has to name.
    pub fn foreign_directory(vendor: &str, drives: &[Vec<RootEntry>]) -> Option<(usize, String)> {
        naming::foreign_directory(vendor, drives)
    }
}

/// The default naming.
impl Default for V1Layout {
    fn default() -> Self {
        Self {
            names: naming::default_names(),
        }
    }
}

impl LayoutFormat for V1Layout {
    fn names(&self) -> &StoredNames {
        &self.names
    }

    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        prefixes::internal_name(&self.names, metadata_key)
    }

    fn user_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        prefixes::user_name(&self.names, metadata_key)
    }

    fn decode_format(&self, bytes: &[u8]) -> Result<DriveFormat, LayoutError> {
        record::decode(bytes)
    }

    fn decode_identity(&self, bytes: &[u8]) -> Result<DriveFormat, LayoutError> {
        record::decode_identity(bytes)
    }

    fn encode_format(&self, format: &DriveFormat) -> Vec<u8> {
        record::encode(format)
    }

    fn position(&self, format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
        record::position(format)
    }

    fn drive_id(&self, id: [u8; 16]) -> DriveId {
        DriveId(uuid_text::write(id))
    }

    fn deployment_id(&self, id: [u8; 16]) -> DeploymentId {
        DeploymentId {
            text: uuid_text::write(id),
            bytes: id,
        }
    }

    fn system_path(&self, place: SystemPlace) -> String {
        places::system_path(&self.names.system_directory, place)
    }

    fn check_write_key(&self, key: &str) -> Result<(), LayoutError> {
        keys::check_write(key)
    }

    fn stored_name(&self, key: &str) -> Result<String, LayoutError> {
        keys::stored_name(key)
    }

    fn object_key(&self, stored_name: &str) -> String {
        keys::object_key(stored_name)
    }

    fn object_directory(&self, bucket: &str, key: &str) -> Result<String, LayoutError> {
        keys::object_directory(&self.names.system_directory, bucket, key)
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

    fn upload_name(&self, upload: [u8; 16], started_ns: i64) -> String {
        uploads::name(upload, started_ns)
    }

    fn upload_started_ns(&self, upload_name: &str) -> Option<i64> {
        uploads::started_ns(upload_name)
    }

    fn older_upload_started_ns(&self, upload_name: &str) -> Option<i64> {
        uploads::older_started_ns(upload_name)
    }

    fn upload_set(&self, bucket: &str, key: &str) -> String {
        uploads::set_directory(bucket, key)
    }

    fn upload_directory(&self, bucket: &str, key: &str, upload_name: &str) -> String {
        uploads::directory(bucket, key, upload_name)
    }

    fn upload_id(&self, deployment: &str, upload_name: &str) -> String {
        uploads::client_id(deployment, upload_name)
    }

    fn upload_of(&self, upload_id: &str) -> Result<Option<String>, LayoutError> {
        uploads::name_of(upload_id)
    }
}
