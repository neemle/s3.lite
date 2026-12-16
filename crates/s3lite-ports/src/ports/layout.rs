use s3lite_stored_model::{
    DeploymentId, DriveFormat, DriveId, DrivePosition, LayoutError, ObjectFile, StoredEntry, StoredNames, SystemPlace,
};

/// What things are called on a drive. Paths are relative to the drive root and use `/`; a `bucket` is a volume name and
/// a `key` is an object key as the client wrote it, a folder object ending in `/`.
pub trait LayoutFormat: Send + Sync {
    fn names(&self) -> &StoredNames;

    /// The rest of a metadata key that counts as internal under this naming; `None` for any other key.
    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str>;

    /// The rest of a user metadata key of a name reserved for the server; `None` for any other key.
    fn user_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str>;

    /// Reads a whole record without judging its versions, backend or distribution: that is the caller's to do.
    fn decode_format(&self, record: &[u8]) -> Result<DriveFormat, LayoutError>;

    /// Reads only what places a drive (`this`, `sets`, `distribution`) and passes over everything else; the other
    /// members of the result are empty.
    fn decode_identity(&self, record: &[u8]) -> Result<DriveFormat, LayoutError>;

    fn encode_format(&self, format: &DriveFormat) -> Vec<u8>;

    /// Where the drive a format record belongs to stands in its pool: the first place its identity is found.
    fn position(&self, format: &DriveFormat) -> Result<DrivePosition, LayoutError>;

    /// The identity of a new drive as a writer spells it.
    fn drive_id(&self, id: [u8; 16]) -> DriveId;

    /// The identity of a new deployment as a writer spells it.
    fn deployment_id(&self, id: [u8; 16]) -> DeploymentId;

    fn system_path(&self, place: SystemPlace) -> String;

    /// The rules only writing and multipart operations apply to a key, with those of every request.
    fn check_write_key(&self, key: &str) -> Result<(), LayoutError>;

    /// The key as it is stored and hashed.
    fn stored_name(&self, key: &str) -> Result<String, LayoutError>;

    /// The key a stored name stands for, as a listing gives it.
    fn object_key(&self, stored_name: &str) -> String;

    fn object_directory(&self, bucket: &str, key: &str) -> Result<String, LayoutError>;

    /// A file of `directory`: an object, upload or staging directory.
    fn file_path(&self, directory: &str, file: ObjectFile) -> Result<String, LayoutError>;

    fn entry(&self, name: &str) -> StoredEntry;

    /// The part number of a part file or part record name.
    fn part_number(&self, name: &str) -> Option<u32>;

    /// The name of a new upload, from its identifier and its start time.
    fn upload_name(&self, upload: [u8; 16], started_ns: i64) -> String;

    /// The start time an upload name carries, if it carries one.
    fn upload_started_ns(&self, upload_name: &str) -> Option<i64>;

    /// The start time of an upload name of the older kind, base64url text holding one `x` with the time behind it.
    fn older_upload_started_ns(&self, upload_name: &str) -> Option<i64>;

    /// The directory of an object's uploads below the one all uploads are kept in. It does not judge the key.
    fn upload_set(&self, bucket: &str, key: &str) -> String;

    /// The directory of one upload below the one all uploads are kept in. It does not judge its arguments: the caller
    /// refuses a name that is not one plain path segment.
    fn upload_directory(&self, bucket: &str, key: &str, upload_name: &str) -> String;

    /// The upload id a client is given.
    fn upload_id(&self, deployment: &str, upload_name: &str) -> String;

    /// The upload name inside a client's upload id: `None` when the id holds no `.`, an error when it is no base64url.
    /// The name is as the client made it and may be anything.
    fn upload_of(&self, upload_id: &str) -> Result<Option<String>, LayoutError>;
}
