//! PORT OF go-src/cmd/warm-backend-s3.lite.go (136 lines)
#![warn(unused_must_use)]
use s3lite_ports::cmd::RemoteVersionID;
use anyhow::Result;
use s3lite_ports::cmd::WarmBackendGetOpts;
use s3lite_service_core::cmd::WarmBackendRemote;
use s3lite_xl_storage::cmd::remove_entries;
use async_trait::async_trait;
use std::collections::HashMap;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3c;
use s3lite_s3client::pkg::credentials;


// var _ WarmBackend = (*warmBackendRemote)(nil)

pub const MAX_MULTIPART_PUT_OBJECT_SIZE: i64 = 1024 * 1024 * 1024 * 1024 * 5;
pub const MAX_PARTS_COUNT: i64 = 10000;
pub const MAX_PART_SIZE: i64 = 1024 * 1024 * 1024 * 5;
pub const MIN_PART_SIZE: i64 = 1024 * 1024 * 128; // chosen by us to be optimal for HDDs

/// optimalPartInfo - calculate the optimal part info for a given
/// object size.
///
/// NOTE: Assumption here is that for any object to be uploaded to any S3 compatible
/// object storage it will have the following parameters as constants.
///
///    maxPartsCount - 10000
///    maxMultipartPutObjectSize - 5TiB
pub fn optimal_part_size(object_size: i64) -> Result<i64> {
    let mut object_size = object_size;
    // object size is '-1' set it to 5TiB.
    if object_size == -1 {
        object_size = MAX_MULTIPART_PUT_OBJECT_SIZE;
    }

    // object size is larger than supported maximum.
    if object_size > MAX_MULTIPART_PUT_OBJECT_SIZE {
        return Err(anyhow::anyhow!("entity too large"));
    }

    let configured_part_size = MIN_PART_SIZE;
    // Use floats for part size for all calculations to avoid
    // overflows during float64 to int64 conversions.
    let mut part_size_flt = (object_size / MAX_PARTS_COUNT) as f64;
    part_size_flt = (part_size_flt / (configured_part_size as f64)).ceil() * (configured_part_size as f64);

    // Part size.
    let part_size = part_size_flt as i64;
    if part_size == 0 {
        return Ok(MIN_PART_SIZE);
    }
    Ok(part_size)
}



#[cfg(test)]
pub mod tests;
