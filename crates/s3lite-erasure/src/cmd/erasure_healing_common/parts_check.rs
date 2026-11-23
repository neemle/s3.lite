use s3lite_time::Timestamp;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{CHECK_PART_SUCCESS, CheckPartsResp, FileInfo};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use chrono::{DateTime, Utc};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotStreamSpec, bitrot_verify, conv_part_err_to_int};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::cmd::erasure_healing_common::meta_corrupted::verify_inline_data;

// What checkObjectWithAllParts checks of every disk: the object `bucket`/`object` with `nparts` parts, scanned as `scanMode`.
pub(super) struct PartsCheck<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) bucket: &'a str,
    pub(super) object: &'a str,
    pub(super) scan_mode: admin_types::HealScanMode,
    pub(super) nparts: usize,
}

impl PartsCheck<'_> {
// Records the state of every part on disk `i` in `dataErrsByPart`.
    pub(super) async fn record(&self, disk: &Arc<dyn StorageAPI>, metadata: &FileInfo, i: usize, data_errs_by_part: &mut HashMap<usize, Vec<i32>>) {
        // Always check data, if we got it.
        let meta_data: &[u8] = metadata.data.as_deref().unwrap_or(&[]);
        if (!meta_data.is_empty() || metadata.size == 0) && !metadata.parts.is_empty() {
            data_errs_by_part.get_mut(&0).unwrap()[i] = verify_inline_data(metadata, meta_data).await;
            return;
        }

        let verified = self.verify_on_disk(disk, metadata).await;
        for part in 0..self.nparts {
            data_errs_by_part.get_mut(&part).unwrap()[i] = match &verified {
                Ok(response) => response.results[part],
                Err(verify_err) => conv_part_err_to_int(Some(verify_err)),
            };
        }
    }

// Asks the disk for the state of the parts of `meta`.
    async fn verify_on_disk(&self, disk: &Arc<dyn StorageAPI>, metadata: &FileInfo) -> Result<CheckPartsResp> {
        let (bucket, object) = (self.bucket.to_string(), self.object.to_string());
        let response = match self.scan_mode {
            // disk has a valid xl.meta but may not have all the
            // parts. This is considered an outdated disk, since
            // it needs healing too.
            admin_types::HEAL_DEEP_SCAN => disk.verify_file(self.ctx, bucket, object, metadata.clone()).await,
            _ => disk.check_parts(self.ctx, bucket, object, metadata.clone()).await,
        };
        response.map(|boxed| *boxed)
    }
}
