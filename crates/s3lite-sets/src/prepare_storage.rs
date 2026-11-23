//! PORT OF go-src/cmd/prepare-storage.go (327 lines)
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_erasure::env::EngineHost;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{cfg, host};
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_sysio::fsmode::FileMode;
use crate::cmd::RootXlStorageHost;
use s3lite_types::cmd::StorageError;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use anyhow::anyhow;
use s3lite_xl_storage::cmd::make_all_directories;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_types::cmd::os_err_to_file_err;
use s3lite_xl_storage::cmd::remove_directory_tree;
use s3lite_xl_storage::cmd::rename_all;
use crate::cmd::rename_all_bucket_metacache;
use crate::cmd::storage_log_if;



/// Cleans up the tmp directory of one local drive at startup.
struct DriveTmpCleanup<'a> {
    host: RootXlStorageHost,
    disk_path: &'a str,
    sys_dirs: &'a SysDirs,
}

impl DriveTmpCleanup<'_> {
    fn tmp_old_path(&self) -> String {
        path_join(&[self.disk_path, &(self.sys_dirs.tmp().to_string() + "-old")])
    }

    // Need to move temporary objects left behind from previous run of s3.lite server to a unique directory under
    // `sysMetaTmpBucket-old` to clean up `sysMetaTmpBucket` for the current run.
    //
    // /disk1/<system directory>/tmp-old/
    //  |__ 33a58b40-aecc-4c9f-a22f-ff17bfa33b62
    //  |__ e870a2c1-d09c-450c-a69c-6eaa54a89b3e
    //
    // In this example, `33a58b40-aecc-4c9f-a22f-ff17bfa33b62` directory contains
    // temporary objects from one of the previous runs of s3.lite.
    fn move_tmp_aside(&self) {
        let tmp_path = path_join(&[self.disk_path, self.sys_dirs.tmp()]);
        let tmp_old = path_join(&[&self.tmp_old_path(), &must_get_uuid()]);
        let Err(error) = rename_all(&self.host, &tmp_path, &tmp_old, self.disk_path) else {
            return;
        };
        if !s3lite_errkit::has(&error, &StorageError::FileNotFound) {
            storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to rename ({} -> {}) {}, drive may be faulty, please investigate",
                tmp_path,
                tmp_old,
                os_err_to_file_err(Some(error)).unwrap())), &[]);
        }
    }

    fn make_trash_directory(&self) {
        let trash = path_join(&[self.disk_path, self.sys_dirs.trash()]);
        if let Err(error) = make_all_directories(&self.host, &trash, FileMode(0o777), self.disk_path) {
            storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to create ({}) {}, drive may be faulty, please investigate",
                path_join(&[self.disk_path, self.sys_dirs.tmp()]),
                error)), &[]);
        }
    }

    /// Deletes all temporary files created for the DirectIO write check.
    fn remove_writable_check_files(&self) {
        let pattern = std::path::Path::new(self.disk_path).join(".writable-check-*.tmp").to_string_lossy().to_string();
        let files: Vec<std::path::PathBuf> = glob::glob(&pattern).map(|paths| paths.filter_map(std::result::Result::ok).collect()).unwrap_or_default();
        for file in files {
            self.remove_in_background(file.to_string_lossy().to_string());
        }
    }

    fn remove_in_background(&self, path: String) {
        let host = self.host;
        tokio::task::spawn_blocking(move || {
            let _ = remove_directory_tree(&host, &path);
        });
    }

    /// Renames and schedules for purging all bucket metacache.
    fn purge_bucket_metacache(&self) {
        let (host, disk_path, sys_dirs) = (self.host, self.disk_path.to_string(), self.sys_dirs.clone());
        tokio::task::spawn_blocking(move || {
            let _ = rename_all_bucket_metacache(host, &disk_path, &sys_dirs);
        });
    }

    fn run(&self) {
        self.move_tmp_aside();
        self.make_trash_directory();
        self.remove_writable_check_files();
        // Remove the entire folder in case there are leftovers that didn't get cleaned up before restart.
        self.remove_in_background(self.tmp_old_path());
        self.purge_bucket_metacache();
    }
}

// Cleans up tmp directory of the local disk.
pub fn bg_format_erasure_cleanup_tmp(host: RootXlStorageHost, disk_path: &str, sys_dirs: &SysDirs) {
    DriveTmpCleanup { host, disk_path, sys_dirs }.run();
}










#[cfg(test)]
#[path = "prepare_storage_tests.rs"]
mod prepare_storage_tests;
