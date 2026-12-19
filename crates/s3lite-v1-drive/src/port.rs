//! The drive as the core sees it.

use crate::drive::V1Drive;
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirectory, Deletion, DriveCounters, DriveError, DriveId, FileStat, Location, NewVersion, ObjectDeletions,
    ObjectVersion, PartState, ReadVersion, Removing, ScanDepth, UploadCommit, Version, VersionId, VolumeInfo,
    WalkEntry, WalkRequest,
};
use std::io::Read;
use std::sync::atomic::AtomicBool;

impl Drive for V1Drive {
    fn drive_id(&self) -> Result<DriveId, DriveError> {
        self.current_id()
    }

    fn healing(&self) -> Result<bool, DriveError> {
        self.needs_healing()
    }

    fn counters(&self) -> DriveCounters {
        self.read_counters()
    }

    fn make_volume(&self, volume: &str) -> Result<(), DriveError> {
        self.create_volume(volume)
    }

    fn make_volumes(&self, volumes: &[&str]) -> Result<(), DriveError> {
        self.create_volumes(volumes)
    }

    fn list_volumes(&self) -> Result<Vec<String>, DriveError> {
        self.volume_names()
    }

    fn stat_volume(&self, volume: &str) -> Result<VolumeInfo, DriveError> {
        self.examine_volume(volume)
    }

    fn delete_volume(&self, volume: &str, force: bool) -> Result<(), DriveError> {
        self.remove_volume(volume, force)
    }

    fn list_directory(&self, at: Location<'_>, count: usize) -> Result<Vec<String>, DriveError> {
        self.list(at, count)
    }

    fn read_all(&self, at: Location<'_>) -> Result<Vec<u8>, DriveError> {
        self.whole(at)
    }

    fn write_all(&self, at: Location<'_>, bytes: &[u8]) -> Result<(), DriveError> {
        self.overwrite(at, bytes)
    }

    fn create_file(&self, at: Location<'_>, size: Option<u64>, source: &mut dyn Read) -> Result<(), DriveError> {
        self.create(at, size, source)
    }

    fn append_file(&self, at: Location<'_>, bytes: &[u8]) -> Result<(), DriveError> {
        self.append(at, bytes)
    }

    fn read_at(&self, at: Location<'_>, offset: u64, buffer: &mut [u8]) -> Result<usize, DriveError> {
        self.positional(at, offset, buffer)
    }

    fn read_stream(
        &self,
        at: Location<'_>,
        offset: u64,
        length: Option<u64>,
    ) -> Result<Box<dyn Read + Send>, DriveError> {
        self.stream(at, offset, length)
    }

    fn rename_file(&self, from: Location<'_>, to: Location<'_>) -> Result<(), DriveError> {
        self.move_file(from, to)
    }

    fn rename_part(&self, from: Location<'_>, to: Location<'_>, record: &[u8]) -> Result<(), DriveError> {
        self.move_part(from, to, record)
    }

    fn delete_path(&self, at: Location<'_>, how: Removing) -> Result<(), DriveError> {
        self.delete_at(at, how)
    }

    fn delete_paths(&self, volume: &str, paths: &[&str]) -> Result<(), DriveError> {
        self.delete_many(volume, paths)
    }

    fn stat_files(&self, at: Location<'_>, pattern: bool) -> Result<Vec<FileStat>, DriveError> {
        self.stat(at, pattern)
    }

    fn purge_trash(&self) -> Result<(), DriveError> {
        self.empty_trash()
    }

    fn read_record(&self, at: Location<'_>, with_data: bool) -> Result<Vec<u8>, DriveError> {
        self.record(at, with_data)
    }

    fn read_version(
        &self,
        at: Location<'_>,
        id: Option<VersionId>,
        with_data: bool,
    ) -> Result<ReadVersion, DriveError> {
        self.version(at, id, with_data)
    }

    fn write_version(&self, at: Location<'_>, write: NewVersion, cancel: &AtomicBool) -> Result<(), DriveError> {
        self.add_version(at, write, None, cancel).map(|_| ())
    }

    fn update_version(
        &self,
        at: Location<'_>,
        version: Version,
        persist: bool,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        self.change_version(at, version, persist, cancel)
    }

    fn delete_version(&self, at: Location<'_>, deletion: Deletion, cancel: &AtomicBool) -> Result<(), DriveError> {
        self.remove_version(at, deletion, cancel)
    }

    fn delete_versions(
        &self,
        volume: &str,
        objects: Vec<ObjectDeletions>,
        cancel: &AtomicBool,
    ) -> Vec<Result<(), DriveError>> {
        self.delete_objects(volume, objects, cancel)
    }

    fn remove_unreferenced(&self, at: Location<'_>, cancel: &AtomicBool) -> Result<(), DriveError> {
        self.clean(at, cancel)
    }

    fn commit_upload(
        &self,
        commit: UploadCommit<'_>,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError> {
        self.commit(commit, cancel)
    }

    fn check_parts(
        &self,
        at: Location<'_>,
        version: &ObjectVersion,
        inline: Option<&[u8]>,
    ) -> Result<Vec<PartState>, DriveError> {
        self.inspect(at, version, inline, ScanDepth::Normal)
    }

    fn verify_parts(
        &self,
        at: Location<'_>,
        version: &ObjectVersion,
        inline: Option<&[u8]>,
    ) -> Result<Vec<PartState>, DriveError> {
        self.inspect(at, version, inline, ScanDepth::Deep)
    }

    fn read_part_records(
        &self,
        volume: &str,
        paths: &[&str],
    ) -> Result<Vec<Result<Vec<u8>, DriveError>>, DriveError> {
        self.part_records(volume, paths)
    }

    fn walk(
        &self,
        request: &WalkRequest,
        emit: &mut dyn FnMut(WalkEntry) -> Result<(), DriveError>,
    ) -> Result<(), DriveError> {
        self.walk_volume(request, emit)
    }
}
