use crate::files::Files;
use crate::local::LocalFiles;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_ports::ports::oldest::OldestFormat;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{DriveError, DriveId, DrivePosition, SystemPlace};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

/// The format ports a drive works with.
#[derive(Clone)]
pub struct Formats {
    pub layout: Arc<dyn LayoutFormat>,
    pub metadata: Arc<dyn MetadataFormat>,
    pub shards: Arc<dyn ShardFormat>,
    pub oldest: Arc<dyn OldestFormat>,
}

#[derive(Debug, Clone)]
pub struct DriveSettings {
    pub root: PathBuf,
    /// Where the drive is configured to stand in its pool, if it is configured to stand anywhere.
    pub position: Option<DrivePosition>,
    /// The build time stamp written into new versions.
    pub writer_stamp: u64,
    /// Every file system is flushed after each upload commit.
    pub global_sync: bool,
}

/// What a format record looked like when its identity was last read.
pub(crate) type Seen = (Option<SystemTime>, u64);

/// A local drive.
pub struct V1Drive {
    pub(crate) files: Arc<dyn Files>,
    pub(crate) formats: Formats,
    pub(crate) settings: DriveSettings,
    pub(crate) known_id: Mutex<Option<(Seen, DriveId)>>,
    /// Whether the format record gave the drive the layout of the first servers, as of when it was last read.
    pub(crate) known_layout: Mutex<Option<(Seen, bool)>>,
    pub(crate) counting: Mutex<()>,
}

/// A lock that guards nothing a panic could leave half done.
pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl V1Drive {
    /// Opens the drive at `settings.root`, creating it when it is missing.
    pub fn open(settings: DriveSettings, formats: Formats) -> Result<Self, DriveError> {
        Self::open_on(Arc::new(LocalFiles), settings, formats)
    }

    pub(crate) fn open_on(
        files: Arc<dyn Files>,
        settings: DriveSettings,
        formats: Formats,
    ) -> Result<Self, DriveError> {
        let mut drive = Self {
            files,
            formats,
            settings,
            known_id: Mutex::new(None),
            known_layout: Mutex::new(None),
            counting: Mutex::new(()),
        };
        drive.prepare()?;
        Ok(drive)
    }

    /// A place of the system directory, as a path of this server.
    pub(crate) fn system(&self, place: SystemPlace) -> PathBuf {
        self.settings.root.join(self.formats.layout.system_path(place))
    }
}
