use crate::internal::ioutil as xioutil;
use crate::cmd::os_instrumented::{
    duplicate, fdatasync, file_metadata, lstat, open_file, remove_entries,
};
use crate::cmd::os_reliable::{open_file_all, remove_directory_tree, rename_all};
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, is_sys_err_not_dir, os_is_not_exist,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use crate::internal::disk;
use crate::cmd::xl_storage_noatime_supported::READ_MODE;
use crate::support::{context_canceled, file_err};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use s3lite_sysio::fsops;
use s3lite_sysio::fsops::oflag;
use crate::cmd::xl_storage_disk_id_check::disk_health_writer;
use s3lite_ports::ports::storage::StoragePath;
use crate::cmd::xl_storage::check_path_length;
use crate::cmd::xl_storage::err_error::{check_written, common_open_error, ctx_canceled_err};
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage::ByteRange;
use crate::cmd::xl_storage::SyncFileSource;
use crate::cmd::xl_storage::DirectWrite;
use crate::cmd::xl_storage::WriteSpec;
use crate::cmd::xl_storage::PartCheck;

impl XlStorage {
// ReadFileStream - Returns the read stream of the file.
    pub(crate) async fn read_file_stream(&self, _ctx: &Ctx, volume: &str, path: &str, range: ByteRange) -> Result<Box<dyn std::io::Read + Send>> {
        let ByteRange { offset, length } = range;
        if offset < 0 {
            return Err(RequestError::InvalidArgument.into());
        }

        let volume_dir = self.get_vol_dir(volume)?;

        // Validate effective path length before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        let mut file = open_file(&*self.host, &file_path, READ_MODE, FileMode(0o666))
            .map_err(|error| self.stream_open_error(error, volume, &volume_dir))?;

        if length < 0 {
            return Ok(Box::new(file));
        }

        let state = file_metadata(&*self.host, &file, &file_path)?;

        // Verify it is a regular file, otherwise subsequent Seek is
        // undefined.
        if !state.is_file() {
            return Err(StorageError::IsNotRegular.into());
        }

        // A range whose end cannot even be counted is one the file does not hold, like one that ends past the file.
        if offset.checked_add(length).is_none_or(|end| (state.len() as i64) < end) {
            // Expected size cannot be satisfied for
            // requested offset and length
            return Err(StorageError::FileCorrupt.into());
        }

        if offset > 0 {
            // The offset is not past the end of the file (checked above) and the file is a regular one, so the seek has
            // nothing to refuse.
            std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(offset as u64)).expect("a regular file can be positioned within its size");
        }
        Ok(Box::new(std::io::Read::take(file, length.max(0) as u64)))
    }

/// streamOpenError maps the error of opening the file of ReadFileStream.
    pub(super) fn stream_open_error(&self, err: Error, volume: &str, volume_dir: &str) -> Error {
        if os_is_not_exist(&err) {
            self.not_found_or_volume_missing(volume, volume_dir)
        } else if is_sys_err_not_dir(&err) {
            StorageError::FileAccessDenied.into()
        } else {
            common_open_error(err)
        }
    }

// CreateFile - creates the file.
    pub(crate) async fn create_file(&self, ctx: &Ctx, origvolume: &str, location: &StoragePath, source: SyncFileSource<'_>) -> Result<()> {
        self.check_orig_volume(origvolume)?;

        let volume_dir = self.get_vol_dir(&location.volume)?;

        let file_path = path_join(&[&volume_dir, &location.path]);
        check_path_length(&file_path)?;

        let parent_file_path = pathx::dir(&file_path);
        let flags = oflag::CREATE | oflag::WRONLY | oflag::EXCL;
        let target = DirectWrite { file_path: &file_path, file_size: source.size, flags, skip_parent: &volume_dir };
        let error = self.write_all_direct(ctx, target, source.reader);
        // defer func() { if err != nil { if volume == sysMetaTmpBucket { removeAll(parentFilePath) } } }()
        if error.is_err()
            && location.volume == self.sys.tmp() {
                // only cleanup parent path if the
                // parent volume name is the tmp volume
                let _ = remove_directory_tree(&*self.host, &parent_file_path);
            }
        error
    }

pub(crate) fn write_all_direct(&self, ctx: &Ctx, target: DirectWrite<'_>, source: &mut dyn std::io::Read) -> Result<()> {
        let skip_parent = if target.skip_parent == "" { self.drive_path.as_str() } else { target.skip_parent };

        let file_size = target.file_size;
        let odirect_enabled = self.host.odirect_enabled() && self.o_direct && file_size > 0;

        // Create top level directories if they don't exist, then open the file.
        let w = match open_file_all(&*self.host, target.file_path, target.flags, odirect_enabled, skip_parent) {
            Ok(w) => w,
            Err(err) => return Err(file_err(err)),
        };

        let small = file_size <= xioutil::SMALL_BLOCK as i64;
        let mut bufp: Box<disk::AlignedBuf> = if small { xioutil::O_DIRECT_POOL_SMALL.get_value() } else { xioutil::O_DIRECT_POOL_LARGE.get_value() };

        let res: Result<()> = (|| {
            // diskHealthWriter takes ownership of a writer, so hand it a dup of the descriptor.
            let mut hw = disk_health_writer(ctx, Box::new(duplicate(&*self.host, &w, target.file_path)?));
            let written = if odirect_enabled {
                xioutil::copy_aligned(&mut hw, source, &mut bufp[..], file_size, &w)?
            } else {
                xioutil::io_copy_buffer(&mut hw, source, &mut bufp[..])?
            };

            // (the reference closes w and returns err on copy failure; w closes on drop here.)
            check_written(written, &target)?;

            // Only interested in flushing the size_t not mtime/atime
            fdatasync(&*self.host, &w, target.file_path)?;

            // Dealing with error returns from close() - 'man 2 close'
            //
            // A careful programmer will check the return value of close(), since it is quite possible that
            // errors on a previous write(2) operation are reported only on the final close() that releases
            // the open file descriptor.
            //
            // Failing to check the return value when closing a file may lead to silent loss of data.
            // This can especially be observed with NFS and with disk quota.
            fsops::close(w).map_err(Into::into)
        })();
        // defer xioutil.ODirectPool{Small,Large}.Put(bufp)
        if small {
            xioutil::O_DIRECT_POOL_SMALL.put(bufp);
        } else {
            xioutil::O_DIRECT_POOL_LARGE.put(bufp);
        }
        res
    }

// writeAllMeta - writes all metadata to a temp file and then links it to the final destination.
    pub(crate) async fn write_all_meta(&self, ctx: &Ctx, volume: &str, path: &str, w: WriteSpec<'_>) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        let tmp_volume_dir = path_join(&[&self.drive_path, self.sys.tmp()]);

        let tmp_file_path = path_join(&[&tmp_volume_dir, &must_get_uuid()]);
        let err: Result<()> = (|| {
            self.write_all_internal(ctx, &tmp_file_path, WriteSpec { skip_parent: &tmp_volume_dir, ..w })?;

            // A flush can stall past the deadline of the call. The caller has then been told that the write failed and
            // may have committed a newer one, which this file must not replace.
            if context_canceled(ctx) {
                return Err(ctx_canceled_err(ctx));
            }
            rename_all(&*self.host, &tmp_file_path, &file_path, &volume_dir)
        })();
        // defer func() { if err != nil { Remove(tmpFilePath) } }()
        if err.is_err() {
            let _ = remove_entries(&*self.host, &tmp_file_path);
        }
        err
    }

/// Stores the changed xl.meta of the object at `path`: the new one is flushed aside and renamed over the old one,
    /// which stays whole on the drive until then.
    pub(crate) async fn replace_xl_meta(&self, ctx: &Ctx, volume: &str, path: &str, data: &[u8]) -> Result<()> {
        let meta_path = path_join(&[path, XL_STORAGE_FORMAT_FILE]);
        self.write_all_meta(ctx, volume, &meta_path, WriteSpec { data, sync: true, skip_parent: "" }).await
    }

// Create or truncate an existing file before writing
    pub(crate) fn write_all_internal(&self, ctx: &Ctx, file_path: &str, w: WriteSpec<'_>) -> Result<()> {
        let WriteSpec { data, sync, skip_parent } = w;
        let flags = oflag::CREATE | oflag::WRONLY | oflag::TRUNC;

        let mut w: std::fs::File;
        if sync {
            // Perform DirectIO along with fdatasync for larger xl.meta, mostly when
            // xl.meta has "inlined data" we prefer writing O_DIRECT and then doing
            // fdatasync() at the end instead of opening the file with O_DSYNC.
            //
            // This is an optimization mainly to ensure faster I/O.
            if data.len() > xioutil::DIRECTIO_ALIGN_SIZE as usize {
                let mut cursor = std::io::Cursor::new(data);
                let target = DirectWrite { file_path, file_size: data.len() as i64, flags, skip_parent };
                return self.write_all_direct(ctx, target, &mut cursor);
            }
            w = self.open_file_sync(file_path, flags, skip_parent)?;
        } else {
            w = self.open_file(file_path, flags, skip_parent)?;
        }

        if let Err(error) = std::io::Write::write_all(&mut w, data) {
            let _ = w.set_len(0); // to indicate that we did partial write.
            return Err(error.into());
        }

        // Dealing with error returns from close() - 'man 2 close'
        //
        // A careful programmer will check the return value of close(), since it is quite possible that
        // errors on a previous write(2) operation are reported only on the final close() that releases
        // the open file descriptor.
        //
        // Failing to check the return value when closing a file may lead to silent loss of data.
        // This can especially be observed with NFS and with disk quota.
        fsops::close(w).map_err(Into::into)
    }

pub(crate) async fn write_whole_file(&self, ctx: &Ctx, volume: &str, path: &str, w: WriteSpec<'_>) -> Result<()> {
        if context_canceled(ctx) {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
        }

        let volume_dir = self.get_vol_dir(volume)?;

        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        self.write_all_internal(ctx, &file_path, w)
    }

pub async fn write_all(&self, ctx: &Ctx, volume: &str, path: &str, bytes: Vec<u8>) -> Result<()> {
        // Specific optimization to avoid re-read from the drives for `format.json`
        // in-case the caller is a network operation.
        if volume == self.sys.meta() && path == FORMAT_CONFIG_FILE {
            let mut guard = self.lock_exclusive();
            guard.format_data = bytes.clone();
        }

        let volume_dir = self.get_vol_dir(volume)?;

        self.write_whole_file(ctx, volume, path, WriteSpec { data: &bytes, sync: true, skip_parent: &volume_dir }).await
    }

// AppendFile - append a byte array at path, if file doesn't exist at
    // path this call explicitly creates it.
    pub async fn append_file(&self, _ctx: &Ctx, volume: &str, path: &str, buffer: Vec<u8>) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;

        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        // Create file if not found. Not doing O_DIRECT here to avoid the code that does buffer aligned writes.
        // AppendFile() is only used by healing code to heal objects written in old format.
        let mut w = self.open_file_sync(&file_path, oflag::CREATE | oflag::APPEND | oflag::WRONLY, &volume_dir)?;
        // defer w.Close() -- closed on drop

        std::io::Write::write_all(&mut w, &buffer)?;

        Ok(())
    }

// checkPart is a light check of an existing and size of a part, without doing a bitrot operation
    // For any unexpected error, return checkPartUnknown (zero)
    pub(crate) fn check_part(&self, check: &PartCheck<'_>) -> i32 {
        let part_path = path_join(&[check.path, check.data_dir, &format!("part.{}", check.part_num)]);
        let file_path = path_join(&[check.volume_dir, &part_path]);
        let state = match lstat(&*self.host, &file_path) {
            Ok(state) => state,
            Err(error) => return self.check_part_lstat_error(check, error),
        };
        if state.is_dir() {
            return CHECK_PART_FILE_NOT_FOUND;
        }
        // Check if shard is truncated.
        if (state.len() as i64) < check.expected_size {
            return CHECK_PART_FILE_CORRUPT;
        }
        CHECK_PART_SUCCESS
    }
}
