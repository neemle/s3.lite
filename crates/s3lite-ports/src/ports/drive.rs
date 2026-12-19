use s3lite_stored_model::{
    DataDirectory, Deletion, DriveCounters, DriveError, DriveId, FileStat, Location, NewVersion, ObjectDeletions,
    ObjectVersion, PartState, ReadVersion, Removing, UploadCommit, Version, VersionId, VolumeInfo, WalkEntry,
    WalkRequest,
};
use std::io::Read;
use std::sync::atomic::AtomicBool;

/// One drive: a directory of a file system, holding volumes. Every call blocks; deadlines, the expected drive identity
/// and health are the guard of the caller around the drive. A `cancel` flag that is set keeps a staged record from
/// being renamed into place.
pub trait Drive: Send + Sync {
    /// The identity the drive's format record gives it now.
    fn drive_id(&self) -> Result<DriveId, DriveError>;

    /// Whether the drive is unformatted or has an unfinished heal.
    fn healing(&self) -> Result<bool, DriveError>;

    fn counters(&self) -> DriveCounters;

    fn make_volume(&self, volume: &str) -> Result<(), DriveError>;

    /// As `make_volume` for each, a volume that exists being no error.
    fn make_volumes(&self, volumes: &[&str]) -> Result<(), DriveError>;

    /// The directories at the drive root that can be volumes, the system directory included, in no order.
    fn list_volumes(&self) -> Result<Vec<String>, DriveError>;

    fn stat_volume(&self, volume: &str) -> Result<VolumeInfo, DriveError>;

    fn delete_volume(&self, volume: &str, force: bool) -> Result<(), DriveError>;

    /// Names, directories ending in `/`, in no order; at most `count` when it is above 0.
    fn list_directory(&self, at: Location<'_>, count: usize) -> Result<Vec<String>, DriveError>;

    fn read_all(&self, at: Location<'_>) -> Result<Vec<u8>, DriveError>;

    fn write_all(&self, at: Location<'_>, bytes: &[u8]) -> Result<(), DriveError>;

    /// A new file of `size` bytes, or of any length when the size is unknown.
    fn create_file(&self, at: Location<'_>, size: Option<u64>, source: &mut dyn Read) -> Result<(), DriveError>;

    fn append_file(&self, at: Location<'_>, bytes: &[u8]) -> Result<(), DriveError>;

    /// One positional read; the count of bytes read.
    fn read_at(&self, at: Location<'_>, offset: u64, buffer: &mut [u8]) -> Result<usize, DriveError>;

    fn read_stream(
        &self,
        at: Location<'_>,
        offset: u64,
        length: Option<u64>,
    ) -> Result<Box<dyn Read + Send>, DriveError>;

    fn rename_file(&self, from: Location<'_>, to: Location<'_>) -> Result<(), DriveError>;

    /// Renames a part file into its upload and writes its record beside it; the two steps are not atomic together.
    fn rename_part(&self, from: Location<'_>, to: Location<'_>, record: &[u8]) -> Result<(), DriveError>;

    fn delete_path(&self, at: Location<'_>, how: Removing) -> Result<(), DriveError>;

    fn delete_paths(&self, volume: &str, paths: &[&str]) -> Result<(), DriveError>;

    /// The file at a path, or with `pattern` every match of `*`, `?`, `[...]` and `**`.
    fn stat_files(&self, at: Location<'_>, pattern: bool) -> Result<Vec<FileStat>, DriveError>;

    fn purge_trash(&self) -> Result<(), DriveError>;

    /// The bytes of the version record of an object.
    fn read_record(&self, at: Location<'_>, with_data: bool) -> Result<Vec<u8>, DriveError>;

    /// The version asked for, or the latest.
    fn read_version(
        &self,
        at: Location<'_>,
        id: Option<VersionId>,
        with_data: bool,
    ) -> Result<ReadVersion, DriveError>;

    fn write_version(&self, at: Location<'_>, write: NewVersion, cancel: &AtomicBool) -> Result<(), DriveError>;

    /// Replaces a version that exists; without `persist` the new record is not flushed.
    fn update_version(
        &self,
        at: Location<'_>,
        version: Version,
        persist: bool,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError>;

    fn delete_version(&self, at: Location<'_>, deletion: Deletion, cancel: &AtomicBool) -> Result<(), DriveError>;

    /// One outcome per object.
    fn delete_versions(
        &self,
        volume: &str,
        objects: Vec<ObjectDeletions>,
        cancel: &AtomicBool,
    ) -> Vec<Result<(), DriveError>>;

    /// Removes data directories and inline entries that no version refers to.
    fn remove_unreferenced(&self, at: Location<'_>, cancel: &AtomicBool) -> Result<(), DriveError>;

    /// Commits a staged upload; the data directory it replaced is for the caller to remove after quorum.
    fn commit_upload(
        &self,
        commit: UploadCommit<'_>,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError>;

    /// One state per part, from file sizes.
    fn check_parts(
        &self,
        at: Location<'_>,
        version: &ObjectVersion,
        inline: Option<&[u8]>,
    ) -> Result<Vec<PartState>, DriveError>;

    /// One state per part, from every integrity hash.
    fn verify_parts(
        &self,
        at: Location<'_>,
        version: &ObjectVersion,
        inline: Option<&[u8]>,
    ) -> Result<Vec<PartState>, DriveError>;

    fn read_part_records(
        &self,
        volume: &str,
        paths: &[&str],
    ) -> Result<Vec<Result<Vec<u8>, DriveError>>, DriveError>;

    /// The entries below a directory, ascending by the bytes of their names.
    fn walk(
        &self,
        request: &WalkRequest,
        emit: &mut dyn FnMut(WalkEntry) -> Result<(), DriveError>,
    ) -> Result<(), DriveError>;
}
