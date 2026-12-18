use crate::internal::ioutil as xioutil;
use crate::cmd::os_instrumented::rename;
use crate::cmd::os_reliable::make_all_directories;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::{
    FileInfo, LEGACY_DATA_DIR, RenameDataResp, RenameOptions, XlMetaV1Object, XlMetaV2, is_sys_err_not_dir, is_xl2_v1_format,
    meta_data_pool_put, os_is_not_exist,
};
use s3lite_types::cmd::storage_errors::StorageError;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use crate::support::{storage_log_once_if, file_err};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::os_readdir_common::read_dir;
use crate::cmd::os_unix::global_sync;
use s3lite_ports::ports::storage::RenameMove;
use crate::cmd::xl_storage::check_path_length;
use crate::cmd::xl_storage::err_error::data_paths;
use crate::cmd::xl_storage::error_glob::{add_renamed_version, marshal_xl_meta};
use crate::cmd::xl_storage::metadata_format::metadata_format;
use s3lite_ports::ports::metadata::MetadataFormat;
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage::rename_state::RenameState;

impl XlStorage {
// RenameData - rename source path to destination path atomically, metadata and data directory.
    pub async fn rename_data(&self, ctx: &Ctx, mv: &RenameMove, file_info: FileInfo, _opts: RenameOptions) -> Result<RenameDataResp> {
        let mut res = RenameDataResp::default();
        // The body of the function; the deferred closure runs on `err` afterwards.
        let result = self.rename_data_body(ctx, mv, &file_info, &mut res).await;

        // defer func() { ... }()
        if let Err(error) = &result {
            self.log_rename_data_error(ctx, mv, error);
        }
        if self.global_sync {
            global_sync(&*self.host);
        }
        result?;
        Ok(res)
    }

pub(super) async fn rename_data_body(&self, ctx: &Ctx, mv: &RenameMove, file_info: &FileInfo, res: &mut RenameDataResp) -> Result<()> {
        let mut state = self.plan_rename(mv, file_info)?;

        let format_legacy = {
            let guard = self.r_lock();
            guard.format_legacy
        };

        let dst_buf = self.read_dst_meta(&state, format_legacy)?;
        state.set_dst_buf(dst_buf);

        let record = self.load_dst_meta(ctx, &mut state, format_legacy).await?;

        let (new_dst_buf, versions) = match add_renamed_version(self.host.xl_meta_settings(), &record, file_info, state.healing, res) {
            Ok(renamed) => renamed,
            Err(error) => {
                self.rollback_legacy(&state).await;
                return Err(error);
            }
        };
        state.old_data_dir = res.old_data_dir.clone();

        if versions <= 10 {
            // any number of versions beyond this is excessive avoid healing such objects in this manner, let it
            // heal during the regular scanner cycle. Mirrored bug for bug: a non-empty Sign from a Rust drive
            // next to empty ones from the reference drives makes reduceCommonVersions index an empty slice
            // (binary.BigEndian.Uint64 panics) in a mixed cluster.
            res.sign = Vec::new();
        }

        // defer metaDataPoolPut(newDstBuf) -- the buffer is simply dropped on error paths below
        let committed = self.commit_rename(ctx, &state, &new_dst_buf).await;
        meta_data_pool_put(new_dst_buf);
        committed
    }

/// planRename resolves the paths of a rename and checks both volumes.
    pub(super) fn plan_rename<'a>(&self, mv: &'a RenameMove, file_info: &FileInfo) -> Result<RenameState<'a>> {
        let (src_path, dst_path) = (mv.src.path.as_str(), mv.dst.path.as_str());
        let src_volume_dir = self.get_vol_dir(&mv.src.volume)?;

        let dst_volume_dir = self.get_vol_dir(&mv.dst.volume)?;

        // Stat a volume entry.
        self.check_volume_access(&mv.src.volume, &src_volume_dir, StorageError::VolumeAccessDenied)?;
        self.check_volume_access(&mv.dst.volume, &dst_volume_dir, StorageError::VolumeAccessDenied)?;

        let src_file_path = pathx::join(&[src_volume_dir.as_str(), &path_join(&[src_path, XL_STORAGE_FORMAT_FILE])]);
        let dst_file_path = pathx::join(&[dst_volume_dir.as_str(), &path_join(&[dst_path, XL_STORAGE_FORMAT_FILE])]);

        let (src_data_path, dst_data_path) = data_paths(file_info, &src_volume_dir, &dst_volume_dir, mv);

        check_path_length(&src_file_path)?;

        check_path_length(&dst_file_path)?;

        let data_not_inline = src_data_path != "" && file_info.data.as_ref().map_or(0, std::vec::Vec::len) == 0 && file_info.size > 0;
        Ok(RenameState {
            mv,
            dst_object_dir: path_join(&[&dst_volume_dir, dst_path]),
            src_volume_dir,
            dst_volume_dir,
            src_file_path,
            dst_file_path,
            src_data_path,
            dst_data_path,
            dst_buf: Vec::new(),
            skip_parent: String::new(),
            legacy_data_path: String::new(),
            legacy_entries: Vec::new(),
            legacy_preserved: false,
            healing: file_info.healing(),
            data_not_inline,
            old_data_dir: String::new(),
        })
    }

/// readDstMeta reads the current xl.meta of the destination; none yet gives an empty buffer. With the legacy
    /// format enabled a legacy xl.json is renamed into place first.
    pub(super) fn read_dst_meta(&self, state: &RenameState<'_>, format_legacy: bool) -> Result<Vec<u8>> {
        let error = match xioutil::read_file(&state.dst_file_path) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => error,
        };
        // handle situations when dstFilePath is 'file'
        // for example such as someone is trying to
        // upload an object such as `prefix/object/xl.meta`
        // where `prefix/object` is already an object
        if is_sys_err_not_dir(&error) {
            return Err(StorageError::FileAccessDenied.into());
        }
        if !os_is_not_exist(&error) {
            return Err(file_err(error));
        }
        if !format_legacy {
            return Ok(Vec::new());
        }
        // StorageError::FileNotFound comes here.
        match self.rename_legacy_metadata(&state.dst_volume_dir, &state.mv.dst.path) {
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => return Ok(Vec::new()),
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        match xioutil::read_file(&state.dst_file_path) {
            Ok(bytes) => Ok(bytes),
            Err(error) if os_is_not_exist(&error) => Ok(Vec::new()),
            Err(error) => Err(file_err(error)),
        }
    }

/// loadDstMeta loads the destination's xl.meta and moves the legacy data that has to be preserved (could be slow,
    /// but at max there can be 10,000 parts). The record of the destination, empty when there is none to keep.
    pub(super) async fn load_dst_meta(&self, ctx: &Ctx, state: &mut RenameState<'_>, format_legacy: bool) -> Result<Vec<u8>> {
        let record = self.parse_dst_meta_or_legacy(ctx, state, format_legacy)?;
        if format_legacy {
            state.legacy_data_path = path_join(&[&state.dst_volume_dir, &state.mv.dst.path, LEGACY_DATA_DIR]);
            if state.legacy_preserved {
                self.move_legacy_entries(state).await?;
            }
        }
        Ok(record)
    }

/// parseDstMetaOrLegacy loads the destination's xl.meta and notes in `st` which legacy data has to be preserved.
    pub(super) fn parse_dst_meta_or_legacy(&self, ctx: &Ctx, state: &mut RenameState<'_>, format_legacy: bool) -> Result<Vec<u8>> {
        if !state.dst_buf.is_empty() {
            let (record, legacy_preserved) = self.parse_dst_meta(ctx, &state.dst_buf, &state.dst_file_path, state.healing)?;
            state.legacy_preserved = legacy_preserved;
            return Ok(record);
        }
        // It is possible that some drives may not have `xl.meta` file
        // in such scenarios verify if at least `part.1` files exist
        // to verify for legacy version.
        if format_legacy {
            // We only need this code if we are moving
            // from `xl.json` to `xl.meta`, we can avoid
            // one extra readdir operation here for all
            // new deployments.
            state.legacy_entries = self.legacy_part_entries(&state.dst_object_dir)?;
            state.legacy_preserved = !state.legacy_entries.is_empty();
        }
        Ok(Vec::new())
    }

/// parseDstMeta parses a non-empty xl.meta of the destination into the record to add the version to. The flag tells that
    /// the content was a legacy xl.json whose data has to be preserved. A record of this format that cannot be read is the
    /// only metadata of the versions in it: it is refused, and only a heal, which writes the object again, drops it. So is
    /// content that is neither this format nor a legacy xl.json that parses.
    pub(super) fn parse_dst_meta(&self, ctx: &Ctx, dst_buf: &[u8], dst_file_path: &str, healing: bool) -> Result<(Vec<u8>, bool)> {
        let settings = self.host.xl_meta_settings();
        if is_xl2_v1_format(dst_buf) {
            // a record the server reads is never dropped, whatever the codec makes of it: the write refuses it
            let readable = metadata_format(settings).decode(dst_buf).is_ok() || XlMetaV2::with_settings(settings).load(dst_buf).is_ok();
            if readable {
                return Ok((dst_buf.to_vec(), false));
            }
            if !healing {
                return Err(StorageError::FileCorrupt.into());
            }
            // Data appears corrupt, and the heal brings the object back from the other drives. Drop data.
            return Ok((Vec::new(), false));
        }
        // This code-path is to preserve the legacy data.
        let legacy: Result<XlMetaV1Object> = serde_json::from_slice(dst_buf).map_err(Into::into);
        let mut xl_meta_legacy = match legacy {
            Ok(left) => left,
            Err(error) => {
                return Self::unreadable_destination(ctx, &error, dst_file_path, healing);
            }
        };
        xl_meta_legacy.data_dir = LEGACY_DATA_DIR.to_string();
        let mut xl_meta = XlMetaV2::with_settings(settings);
        match xl_meta.add_legacy(xl_meta_legacy) {
            Ok(()) => Ok((marshal_xl_meta(&xl_meta), true)),
            Err(error) => {
                storage_log_once_if(ctx, Some(&error), &("read-data-add-legacy-".to_string() + dst_file_path), &[]);
                Ok((Vec::new(), true))
            }
        }
    }

    /// The destination that is neither a record of this format nor a legacy xl.json that parses (a record of another major
    /// version, a cut header, garbage) is as much the only metadata of its versions as a record that cannot be read: only a
    /// heal, which writes the object again from the other drives, drops it.
    fn unreadable_destination(ctx: &Ctx, error: &anyhow::Error, dst_file_path: &str, healing: bool) -> Result<(Vec<u8>, bool)> {
        storage_log_once_if(ctx, Some(error), &("read-data-unmarshal-".to_string() + dst_file_path), &[]);
        if healing {
            return Ok((Vec::new(), false));
        }
        Err(StorageError::FileCorrupt.into())
    }

/// legacyPartEntries lists the entries of an object directory that holds legacy `part.N` files, none otherwise.
    pub(super) fn legacy_part_entries(&self, object_dir: &str) -> Result<Vec<String>> {
        let entries = match read_dir(&*self.host, object_dir) {
            Ok(entries) => entries,
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => Vec::new(),
            Err(error) => return Err(file_err(error)),
        };
        let has_legacy_part = entries.iter().any(|entry| {
            (entry != XL_STORAGE_FORMAT_FILE) & !entry.ends_with(SLASH_PATH_SEPARATOR) & entry.starts_with("part.")
        });
        Ok(if has_legacy_part { entries } else { Vec::new() })
    }

/// moveLegacyEntries moves the legacy data of the destination into its legacy data dir.
    pub(super) async fn move_legacy_entries(&self, state: &RenameState<'_>) -> Result<()> {
        if state.legacy_entries.is_empty() {
            return Ok(());
        }
        // legacy data dir means its old content, honor system umask.
        if let Err(error) = make_all_directories(&*self.host, &state.legacy_data_path, FileMode(0o777), &state.dst_volume_dir) {
            // any failed mkdir-calls delete them.
            self.rollback_legacy(state).await;
            return Err(file_err(error));
        }
        for entry in state.legacy_entries.iter() {
            // Skip xl.meta renames further, also ignore any directories such as `legacyDataDir`
            if (entry == XL_STORAGE_FORMAT_FILE) | entry.ends_with(SLASH_PATH_SEPARATOR) {
                continue;
            }

            let from = path_join(&[&state.dst_object_dir, entry]);
            if let Err(error) = rename(&*self.host, &from, &path_join(&[&state.legacy_data_path, entry])) {
                // Any failed rename calls un-roll previous transaction.
                self.rollback_legacy(state).await;

                return Err(file_err(error));
            }
        }
        Ok(())
    }

/// rollbackLegacy un-rolls the preserved legacy data after a failed step.
    pub(super) async fn rollback_legacy(&self, state: &RenameState<'_>) {
        if state.legacy_preserved {
            let _ = self.delete_file(&state.dst_volume_dir, &state.legacy_data_path, true, false).await;
        }
    }
}
