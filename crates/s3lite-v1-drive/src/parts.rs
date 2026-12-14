//! Checking the parts of a version and reading part records.

use crate::drive::V1Drive;
use crate::errors::{found, from_io, from_shards};
use crate::paths::check_path;
use crate::records::Object;
use crate::rename::PART_RECORD_SUFFIX;
use crate::versions::geometry;
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{
    DriveError, Location, ObjectFile, ObjectVersion, PartHome, PartState, ScanDepth, ShardSource, ShardState,
};
use std::path::Path;

fn code(state: ShardState) -> PartState {
    match state {
        ShardState::Sound => PartState::Sound,
        ShardState::Missing => PartState::FileNotFound,
        ShardState::Short | ShardState::Damaged => PartState::FileCorrupt,
    }
}

/// What is checked of each part of a version.
struct Check<'check> {
    version: &'check ObjectVersion,
    coder: Box<dyn ShardCoder>,
    depth: ScanDepth,
}

impl V1Drive {
    fn part_on_drive(
        &self,
        object: &Object<'_>,
        check: &Check<'_>,
        number: i64,
        stored: u64,
    ) -> Result<PartState, DriveError> {
        let number = u32::try_from(number).map_err(|_| DriveError::FileCorrupt)?;
        let home = PartHome::DataDirectory(check.version.data_dir);
        let part = self.file_of(&object.volume, object.at.path, ObjectFile::Part(home, number))?;
        let Some(info) = found(self.files.info(&part))?.filter(|info| !info.directory) else {
            return Ok(PartState::FileNotFound);
        };
        if check.depth == ScanDepth::Normal {
            return Ok(code(check.coder.check_size(stored, info.length)));
        }
        let bytes = self.files.read(&part).map_err(|error| from_io(&error))?;
        let state = check.coder.scan(stored, check.depth, ShardSource::Drive(&bytes));
        state.map(code).map_err(from_shards)
    }

    /// A shard held with the record is verified in full by every check.
    fn part_state(
        &self,
        object: &Object<'_>,
        check: &Check<'_>,
        index: usize,
        inline: Option<&[u8]>,
    ) -> Result<PartState, DriveError> {
        let stored = check.version.parts.stored_sizes.get(index).copied();
        let stored = stored.and_then(|stored| u64::try_from(stored).ok()).ok_or(DriveError::FileCorrupt)?;
        let Some(shard) = inline else {
            return self.part_on_drive(object, check, check.version.parts.numbers[index], stored);
        };
        let state = check.coder.scan(stored, check.depth, ShardSource::Memory(shard));
        state.map(code).map_err(from_shards)
    }

    pub(crate) fn inspect(
        &self,
        at: Location<'_>,
        version: &ObjectVersion,
        inline: Option<&[u8]>,
        depth: ScanDepth,
    ) -> Result<Vec<PartState>, DriveError> {
        let count = version.parts.numbers.len();
        let object = match self.object(at) {
            Ok(object) => object,
            Err(DriveError::VolumeNotFound) => return Ok(vec![PartState::VolumeNotFound; count]),
            Err(error) => return Err(error),
        };
        let coder = self.formats.shards.coder(geometry(version)).map_err(from_shards)?;
        let check = Check { version, coder, depth };
        let states = (0..count).map(|index| {
            let state = self.part_state(&object, &check, index, inline);
            state.unwrap_or(PartState::Unknown)
        });
        Ok(states.collect())
    }

    fn part_record(&self, volume: &Path, path: &str) -> Result<Vec<u8>, DriveError> {
        check_path(path)?;
        // A part record without its part counts for nothing.
        if let Some(part) = path.strip_suffix(PART_RECORD_SUFFIX) {
            let part = found(self.files.info(&volume.join(part)))?;
            part.filter(|info| !info.directory).ok_or(DriveError::PartFileNotFound)?;
        }
        found(self.files.read(&volume.join(path)))?.ok_or(DriveError::PartFileNotFound)
    }

    pub(crate) fn part_records(
        &self,
        volume: &str,
        paths: &[&str],
    ) -> Result<Vec<Result<Vec<u8>, DriveError>>, DriveError> {
        let volume = self.volume(volume)?;
        Ok(paths.iter().map(|path| self.part_record(&volume, path)).collect())
    }
}
