use s3lite_stored_model::{
    DeploymentId, DriveFormat, DrivePosition, LayoutError, ObjectFile, StoredEntry, StoredNames, SystemPlace,
};

/// What things are called on a drive. Paths are relative to the drive root and use `/`; a `bucket` is a volume name and
/// a `key` is an object key as the client wrote it, a folder object ending in `/`.
pub trait LayoutFormat: Send + Sync {
    fn names(&self) -> &StoredNames;

    /// The rest of an internal metadata key, under either spelling of the prefix; `None` for any other key.
    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str>;

    fn decode_format(&self, record: &[u8]) -> Result<DriveFormat, LayoutError>;

    fn encode_format(&self, format: &DriveFormat) -> Result<Vec<u8>, LayoutError>;

    /// Where the drive a format record belongs to stands in its pool.
    fn position(&self, format: &DriveFormat) -> Result<DrivePosition, LayoutError>;

    fn system_path(&self, place: SystemPlace) -> String;

    /// The key as it is stored and hashed.
    fn stored_name(&self, key: &str) -> Result<String, LayoutError>;

    /// The key a stored name stands for, as a listing gives it.
    fn object_key(&self, stored_name: &str) -> String;

    fn object_directory(&self, bucket: &str, key: &str) -> Result<String, LayoutError>;

    /// A file of `directory`: an object, upload or staging directory.
    fn file_path(&self, directory: &str, file: ObjectFile) -> Result<String, LayoutError>;

    fn entry(&self, name: &str) -> StoredEntry;

    /// The number of a part file, from its exact name.
    fn part_number(&self, name: &str) -> Option<u32>;

    /// The name of a new upload, from its identifier and its start time.
    fn upload_name(&self, upload: [u8; 16], started_ns: u64) -> String;

    /// The start time an upload name carries, if it carries one.
    fn upload_started_ns(&self, upload_name: &str) -> Option<u64>;

    fn upload_directory(&self, bucket: &str, key: &str, upload_name: &str) -> Result<String, LayoutError>;

    /// The upload id a client is given.
    fn upload_id(&self, deployment: DeploymentId, upload_name: &str) -> Result<String, LayoutError>;

    /// The upload name behind a client's upload id.
    fn upload_of(&self, upload_id: &str) -> Result<String, LayoutError>;
}
