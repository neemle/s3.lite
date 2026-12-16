use crate::prelude::*;
use crate::*;
use crate::internal::ioutil as xioutil;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_time::Timestamp;
use crate::erasure_multipart::read_part::{extract_mod_time_from_upload_id_dir, read_dir_names, time_since};

/// Removes the stale uploads and temporary directories of one drive, throttled by the cleanup sleeper.
pub struct StaleUploadCleaner<'a> {
    pub(super) set: &'a ErasureObjects,
    pub(super) disk: Arc<dyn StorageAPI>,
    pub(super) drive_path: String,
    pub(super) sleeper: Arc<DynamicSleeper>,
    pub(super) xl: Arc<dyn XlStorageHost>,
}

impl StaleUploadCleaner<'_> {
pub(super) async fn run(&self) {
        // readDirFn's filter is synchronous: list the entries first, then run the (async) deadline workers.
        for sha_dir in read_dir_names(&*self.xl, &path_join(&[&self.drive_path, self.set.sys().multipart()])) {
            self.clean_sha_dir(&sha_dir).await;
        }
        for tmp_dir in read_dir_names(&*self.xl, &path_join(&[&self.drive_path, self.set.sys().tmp()])) {
            self.clean_tmp_dir(&tmp_dir).await;
        }
    }

/// Removes the stale uploads of an object, and the object's directory when no upload is left.
    async fn clean_sha_dir(&self, sha_dir: &str) {
        let mut has_skipped_uploads = false;
        for upload_id_dir in read_dir_names(&*self.xl, &path_join(&[&self.drive_path, self.set.sys().multipart(), sha_dir])) {
            if !self.clean_upload(sha_dir, &upload_id_dir).await {
                has_skipped_uploads = true;
            }
        }
        if has_skipped_uploads {
            return;
        }
        // Removing an upload updates the parent's mtime. Remove the parent
        // immediately if it is empty; other uploads keep it in place.
        let parent = path_join(&[&self.drive_path, self.set.sys().multipart(), sha_dir]);
        let xl = self.xl.clone();
        self.run_throttled(move || {
            let _ = remove_entries(&*xl, &parent);
        })
        .await;
    }

/// Moves an upload to the trash when it is stale; false when the upload was kept.
    async fn clean_upload(&self, sha_dir: &str, upload_id_dir: &str) -> bool {
        let upload_id_path = path_join(&[sha_dir, upload_id_dir]);
        let Some(mod_time) = self.upload_mod_time(upload_id_dir, &upload_id_path).await else {
            return false;
        };
        if time_since(&mod_time) < self.set.deps.api_config.get_stale_uploads_expiry() {
            return false;
        }
        self.trash(path_join(&[&self.drive_path, self.set.sys().multipart(), &upload_id_path]), true).await;
        true
    }

/// The creation time of an upload; none when it cannot be read.
    async fn upload_mod_time(&self, upload_id_dir: &str, upload_id_path: &str) -> Option<Timestamp> {
        let mod_time = extract_mod_time_from_upload_id_dir(self.set.deps.layout.as_ref(), upload_id_dir);
        if !timestamp_is_zero(&mod_time) {
            return Some(mod_time);
        }
        // Fallback for older uploads without time in the ID.
        let wait = self.sleeper.timer(&GLOBAL_CONTEXT);
        let location = VersionLoc { origvolume: String::new(), path: StoragePath::new(self.set.sys().multipart().to_string(), upload_id_path.to_string()), version_id: String::new() };
        let file_info = self.disk.read_version(&GLOBAL_CONTEXT, location, ReadOptions::default()).await.ok()?;
        wait.await;
        Some(file_info.mod_time)
    }

async fn clean_tmp_dir(&self, tmp_dir: &str) {
        if tmp_dir.starts_with(".trash") {
            // do not remove .trash/ here, it has its own routines
            return;
        }
        let Ok(volume) = self.disk.stat_vol(&GLOBAL_CONTEXT, path_join(&[self.set.sys().tmp(), tmp_dir])).await else {
            return;
        };
        let is_stale = time_since(&volume.created) > self.set.deps.api_config.get_stale_uploads_expiry();
        self.trash(path_join(&[&self.drive_path, self.set.sys().tmp(), tmp_dir]), is_stale).await;
    }

/// Moves a directory of the drive to the trash when `do_move` holds; the work is throttled either way.
    async fn trash(&self, source: String, do_move: bool) {
        let (xl, drive_path, sys) = (self.xl.clone(), self.drive_path.clone(), self.set.sys().clone());
        self.run_throttled(move || {
            if do_move {
                let target_path = path_join(&[&drive_path, sys.trash(), &must_get_uuid()]);
                let _ = rename_all(&*xl, &source, &target_path, &path_join(&[&drive_path, sys.meta()]));
            }
        })
        .await;
    }

/// Runs the work on a deadline worker, waiting for the sleeper's timer afterwards.
    async fn run_throttled(&self, work: impl FnOnce() + Send + 'static) {
        let worker = xioutil::new_deadline_worker(self.xl.drive_max_timeout());
        let sleeper = self.sleeper.clone();
        let _ = worker
            .run(move || -> Result<()> {
                let wait = sleeper.timer(&GLOBAL_CONTEXT);
                work();
                s3lite_rt::block_on(wait);
                Ok(())
            })
            .await;
    }
}
