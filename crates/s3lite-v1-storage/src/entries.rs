//! Directories and the files in them: listing, appending, moving, removing and looking at.

use crate::V1Storage;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StoragePath;
use s3lite_stored_model::{DriveError, Location, Removing};
use s3lite_types::cmd::{DeleteOptions, StatInfo};

impl V1Storage {
    /// At most `count` names when it is above 0, all of them otherwise; a volume the request comes from must be there.
    pub(crate) async fn list_directory(
        &self,
        ctx: &Ctx,
        origin: String,
        directory: StoragePath,
        count: isize,
    ) -> Result<Vec<String>> {
        if ctx.is_cancelled() {
            return Err(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled).into());
        }
        let limit = usize::try_from(count).unwrap_or_default();
        let StoragePath { volume, path } = directory;
        self.on_drive(move |drive| {
            if !origin.is_empty() {
                drive.stat_volume(&origin)?;
            }
            drive.list_directory(Location::new(&volume, &path), limit)
        })
        .await
    }

    pub(crate) async fn append_bytes(&self, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.on_drive(move |drive| drive.append_file(Location::new(&volume, &path), &bytes)).await
    }

    pub(crate) async fn move_file(&self, from: (String, String), to: (String, String)) -> Result<()> {
        let (from, to) = (from, to);
        self.on_drive(move |drive| {
            drive.rename_file(Location::new(&from.0, &from.1), Location::new(&to.0, &to.1))
        })
        .await
    }

    pub(crate) async fn remove_path(&self, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        let how = Removing { recursive: options.recursive, immediate: options.immediate };
        self.on_drive(move |drive| drive.delete_path(Location::new(&volume, &path), how)).await
    }

    pub(crate) async fn remove_paths(&self, volume: String, paths: Vec<String>) -> Result<()> {
        self.on_drive(move |drive| {
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            drive.delete_paths(&volume, &paths)
        })
        .await
    }

    pub(crate) async fn stat_names(&self, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        let stats = self
            .on_drive(move |drive| match drive.stat_files(Location::new(&volume, &path), glob) {
                // a pattern that matches nothing, in a volume that is there or not, is an empty answer; a path is not
                Err(DriveError::PathNotFound | DriveError::VolumeNotFound) if glob => Ok(Vec::new()),
                other => other,
            })
            .await?;
        Ok(stats.into_iter().map(stat_info).collect())
    }
}

fn stat_info(stat: s3lite_stored_model::FileStat) -> StatInfo {
    StatInfo {
        size: i64::try_from(stat.size).unwrap_or(i64::MAX),
        mod_time: stat.modified.map(s3lite_time::Timestamp::from).unwrap_or_default(),
        name: stat.name,
        dir: stat.directory,
        mode: stat.mode,
    }
}
