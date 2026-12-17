use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::drive_format;
use crate::erasure_server_pool_migration::drive_reading::DriveReading;

// DriveVersionReader reads the version list of one object from one drive.
pub struct DriveVersionReader<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) object: ObjectRef<'a>,
    pub(super) disk: &'a Arc<dyn StorageAPI>,
}

impl DriveVersionReader<'_> {
pub(super) async fn read(&self) -> DriveReading {
        match self.disk.read_xl(self.ctx, self.object.bucket.to_string(), self.object.object.to_string(), false).await {
            Ok(raw) => self.decode(raw.buf.as_deref().unwrap_or_default()),
            Err(err) => self.read_failed(err).await,
        }
    }

// allParts=false omits part details, not free versions. Decode every
    // version before concluding absence, so corrupt metadata fails closed.
    fn decode(&self, buf: &[u8]) -> DriveReading {
        match drive_format(XlMetaSettings::default()).all_versions(buf, self.object.bucket, self.object.object, false) {
            Ok(file_info_versions) => DriveReading::Readable(file_info_versions.versions),
            Err(err) => DriveReading::Failed(err),
        }
    }

async fn read_failed(&self, err: Error) -> DriveReading {
        if s3lite_errkit::has(&err, &StorageError::DiskNotFound) {
            DriveReading::Offline
        } else if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
            self.confirm_absence().await
        } else if s3lite_errkit::has(&err, &StorageError::VolumeNotFound) {
            DriveReading::Readable(Vec::new())
        } else {
            DriveReading::Failed(err)
        }
    }

// ReadXL also returns NotFound for an empty xl.meta, and may
    // ignore legacy metadata. Confirm physical absence before using
    // that result as progress. This does not descend into child keys.
    // Both reads run in parallel across drives, once per object.
    async fn confirm_absence(&self) -> DriveReading {
        let path = StoragePath::new(self.object.bucket.to_string(), self.object.object.to_string());
        let entries = match self.disk.list_dir(self.ctx, String::new(), path, -1).await {
            Ok(entries) => entries,
            Err(err) if s3lite_errkit::has(&err, &StorageError::DiskNotFound) => return DriveReading::Offline,
            Err(err) if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::VolumeNotFound) => {
                return DriveReading::Failed(err);
            }
            Err(_) => Vec::new(),
        };
        if entries.iter().any(|entry| entry == XL_STORAGE_FORMAT_FILE || entry == XL_STORAGE_FORMAT_FILE_V1) {
            return DriveReading::Failed(anyhow::Error::new(StorageError::FileCorrupt));
        }
        DriveReading::Readable(Vec::new())
    }
}
