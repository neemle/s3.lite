use crate::prelude::Result;
use crate::{
    BATCH_EXPIRE_NAME, BATCH_KEY_ROTATION_NAME, BatchError, BatchJobInfo, ConfigError,
    ObjectInfo, ObjectLayer, RequestError, SERVER_DEBUG_LOG, admin_types,
    is_err_object_not_found, read_config, save_config, utc_now,
};
use std::time::Duration;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::pkg::console;
use crate::batch_handlers::constants::{BATCH_AUTHORIZED_REPORT_VERSION, BATCH_JOB_REPORTS_PREFIX, BATCH_REPL_NAME, BATCH_REPL_VERSION_V1};
use crate::batch_handlers::batch_object::{first_progress_version, logged, report_header_of};
use crate::batch_handlers::batch_spawn::report_layout_of;
use crate::batch_handlers::batch_job_request::BatchJobRequest;

impl BatchJobInfo {
pub fn get_job_report_path(&self) -> Result<String> {
        let job_type = admin_types::BatchJobType::from(self.job_type.clone());
        let file_name = if job_type == admin_types::BATCH_JOB_REPLICATE {
            BATCH_REPL_NAME
        } else if job_type == admin_types::BATCH_JOB_KEY_ROTATE {
            BATCH_KEY_ROTATION_NAME
        } else if job_type == admin_types::BATCH_JOB_EXPIRE {
            BATCH_EXPIRE_NAME
        } else {
            return Err(anyhow!("unknown job type: {}", self.job_type));
        };
        Ok(path_join(&[BATCH_JOB_REPORTS_PREFIX, &self.job_id, file_name]))
    }

pub async fn load_or_init(&mut self, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest) -> Result<()> {
        let loaded = self.load(ctx, api, job).await;
        if let Err(error) = &loaded
            && s3lite_errkit::has(error, &BatchError::NoSuchJob)
        {
            if let Some(version) = first_progress_version(job) {
                self.version = version;
            }
            return Ok(());
        }
        loaded
    }

pub async fn load(&mut self, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest) -> Result<()> {
        let path = logged(ctx, job.get_job_report_path())?;
        self.load_by_path(ctx, api, &path).await
    }

pub async fn load_by_path(&mut self, ctx: &Ctx, api: &dyn ObjectLayer, path: &str) -> Result<()> {
        let (format, version) = report_header_of(path)?;
        let data = match read_config(ctx, &api, path).await {
            Ok(data) => data,
            Err(error) => {
                if s3lite_errkit::has(&error, &ConfigError::NotFound) || is_err_object_not_found(&error) {
                    return Err(BatchError::NoSuchJob.into());
                }
                return Err(error);
            }
        };
        // An empty file reads as a missing one, so `data` is never empty here.
        if data.len() <= 4 {
            return Err(anyhow!("{}: no data", self.job_type));
        }
        self.check_header(&data, format, version)?;

        let mutex = self.mu.clone();
        let _guard = mutex.write();

        // OK, parse data.
        let mut loaded = BatchJobInfo::default();
        loaded.unmarshal_msg(&data[4..])?;
        *self = loaded;
        self.mu = mutex.clone();

        if self.version != BATCH_REPL_VERSION_V1 as i64 {
            return Err(anyhow!("unexpected batch {} meta version: {}", self.job_type, self.version));
        }

        Ok(())
    }

// The header of a report file: its format, and its version, which is the one of the job kind
    // or the one that tells the job has a submitter.
    fn check_header(&self, data: &[u8], format: u16, version: u16) -> Result<()> {
        let got_format = u16::from_le_bytes([data[0], data[1]]);
        if got_format != format {
            return Err(anyhow!("{}: unknown format: {}", self.job_type, got_format));
        }
        let got_version = u16::from_le_bytes([data[2], data[3]]);
        if got_version != version && got_version != BATCH_AUTHORIZED_REPORT_VERSION {
            return Err(anyhow!("{}: unknown version: {}", self.job_type, got_version));
        }
        Ok(())
    }

pub fn clone(&self) -> BatchJobInfo {
        let _guard = self.mu.read();

        BatchJobInfo {
            version: self.version,
            job_id: self.job_id.clone(),
            job_type: self.job_type.clone(),
            retry_attempts: self.retry_attempts,
            complete: self.complete,
            failed: self.failed,
            start_time: self.start_time,
            last_update: self.last_update,
            bucket: self.bucket.clone(),
            object: self.object.clone(),
            objects: self.objects,
            objects_failed: self.objects_failed,
            delete_markers: self.delete_markers,
            delete_markers_failed: self.delete_markers_failed,
            bytes_transferred: self.bytes_transferred,
            bytes_failed: self.bytes_failed,
            attempts: self.attempts,

            versions_skipped_locked: self.versions_skipped_locked,
            keys_refused: self.keys_refused,
            failure_reason: self.failure_reason.clone(),
            paused_reason: self.paused_reason.clone(),
            ..Default::default()
        }
    }

// countItem counts the outcome of one item in the current attempt of a
    // replicate job, which resets its counters before it retries.
    pub fn count_item(&mut self, size: i64, delete_marker: bool, success: bool) {
        self.attempts += 1;
        if success && delete_marker {
            self.delete_markers += 1;
        } else if success {
            self.objects += 1;
            self.bytes_transferred += size;
        } else if delete_marker {
            self.delete_markers_failed += 1;
        } else {
            self.objects_failed += 1;
            self.bytes_failed += size;
        }
    }

// Saves the report of the job unless it was saved less than `duration` ago.
    pub async fn update_after(&mut self, ctx: &Ctx, api: &dyn ObjectLayer, duration: Duration, job: &BatchJobRequest) -> Result<()> {
        let now = utc_now();
        let mutex = self.mu.clone();
        let guard = mutex.write();
        if (now - self.last_update).num_nanoseconds().unwrap_or(i64::MAX) < duration.as_nanos() as i64 {
            return Ok(());
        }
        let job_type = job.type_();
        let Some((format, mut version, progress_version)) = report_layout_of(&job_type) else {
            return Err(RequestError::InvalidArgument.into());
        };
        self.version = progress_version;
        if *SERVER_DEBUG_LOG {
            console::debugf(&format!("{}: persisting info on drive: threshold:{:?}, {}:{:?}\n", job_type, now - self.last_update, job_type, self));
        }
        self.last_update = now;

        if job.submitter.is_some() {
            version = BATCH_AUTHORIZED_REPORT_VERSION;
        }
        let body = self.marshal_msg(Vec::new());
        drop(guard);

        // The header: the format, then the version.
        let mut data: Vec<u8> = format.to_le_bytes().to_vec();
        data.extend_from_slice(&version.to_le_bytes());
        data.extend_from_slice(&body?);
        let path = logged(ctx, self.get_job_report_path())?;
        save_config(ctx, &api, &path, &data).await
    }

// expireFailures reports whether an expiration job failed to remove an
    // object or a delete marker it matched.
    pub fn expire_failures(&self) -> bool {
        self.objects_failed > 0 || self.delete_markers_failed > 0
    }

pub fn track_current_bucket_object(&mut self, bucket: &str, object: &ObjectInfo, success: bool) {
        let mutex = self.mu.clone();
        let _guard = mutex.write();

        if success {
            self.bucket = bucket.to_string();
            self.object = object.name.clone();
        }
        self.count_item(object.size, object.delete_marker, success);
    }

pub fn reset_replication_attempt(&mut self) {
        let mutex = self.mu.clone();
        let _guard = mutex.write();
        self.complete = false;
        self.failed = false;
        self.objects_failed = 0;
        self.delete_markers_failed = 0;
        self.bucket = String::new();
        self.object = String::new();
        self.objects = 0;
        self.delete_markers = 0;
        self.bytes_failed = 0;
        self.bytes_transferred = 0;
        self.versions_skipped_locked = 0;
    }
}

impl BatchJobInfo {
fn replicate_info(&self) -> admin_types::ReplicateInfo {
        admin_types::ReplicateInfo {
            bucket: self.bucket.clone(),
            object: self.object.clone(),
            objects: self.objects,
            delete_markers: self.delete_markers,
            objects_failed: self.objects_failed,
            delete_markers_failed: self.delete_markers_failed,
            bytes_transferred: self.bytes_transferred,
            bytes_failed: self.bytes_failed,
            ..Default::default()
        }
    }

fn key_rotation_info(&self) -> admin_types::KeyRotationInfo {
        admin_types::KeyRotationInfo { bucket: self.bucket.clone(), object: self.object.clone(), objects: self.objects, objects_failed: self.objects_failed, ..Default::default() }
    }

fn expiration_info(&self) -> admin_types::ExpirationInfo {
        admin_types::ExpirationInfo {
            bucket: self.bucket.clone(),
            object: self.object.clone(),
            objects: self.objects,
            delete_markers: self.delete_markers,
            objects_failed: self.objects_failed,
            delete_markers_failed: self.delete_markers_failed,
            ..Default::default()
        }
    }

pub fn metric(&self) -> admin_types::JobMetric {
        let mut metric = admin_types::JobMetric {
            job_id: self.job_id.clone(),
            job_type: self.job_type.clone(),
            start_time: self.start_time,
            last_update: self.last_update,
            retry_attempts: self.retry_attempts as i32,
            complete: self.complete,
            failed: self.failed,
            ..Default::default()
        };

        if self.job_type == admin_types::BATCH_JOB_REPLICATE.to_string() {
            metric.replicate = Some(self.replicate_info());
        } else if self.job_type == admin_types::BATCH_JOB_KEY_ROTATE.to_string() {
            metric.key_rotate = Some(self.key_rotation_info());
        } else if self.job_type == admin_types::BATCH_JOB_EXPIRE.to_string() {
            metric.expired = Some(self.expiration_info());
        }

        metric
    }
}
