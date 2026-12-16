//! Items lowered out of `cmd/object_api_input_checks` so that the crates form a DAG (services split, phase A).

use base64::Engine;
use s3lite_types::cmd::BucketNameInvalid;
use s3lite_types::cmd::InvalidArgument;
use s3lite_types::cmd::ObjectNameInvalid;
use s3lite_types::cmd::InvalidUploadIDKeyCombination;
use s3lite_types::cmd::MalformedUploadID;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use anyhow::anyhow;
use crate::cmd::check_object_name_for_length_and_slash;
use s3lite_kernel::domain::kernel::objnames::has_suffix;
use s3lite_kernel::domain::kernel::objnames::is_valid_object_name;
use s3lite_kernel::domain::kernel::objnames::is_valid_object_prefix;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_time::Timestamp;
use s3lite_v1_layout::V1Layout;
use s3lite_kernel::domain::kernel::bucketname;
use s3lite_ctx::Ctx;

// Checks on CopyObject arguments, bucket and object.
pub fn check_copy_obj_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_and_object_names(ctx, sys_dirs, bucket, object)
}

// Checks on GetObject arguments, bucket and object.
pub fn check_get_obj_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_and_object_names(ctx, sys_dirs, bucket, object)
}

// Checks on DeleteObject arguments, bucket and object.
pub fn check_del_obj_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_and_object_names(ctx, sys_dirs, bucket, object)
}

// Checks bucket name validity: the system buckets are always valid.
pub fn check_bucket_name(sys_dirs: &SysDirs, bucket: &str) -> Result<()> {
    if !sys_dirs.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

// Checks bucket and object name validity, returns nil if both are valid.
pub fn check_bucket_and_object_names(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_name(sys_dirs, bucket)?;
    // Verify if object is valid.
    if object.is_empty() {
        return Err(ObjectNameInvalid { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
    }
    if !is_valid_object_prefix(object) {
        return Err(ObjectNameInvalid { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

// Checks the bucket and the prefix of a listing.
pub fn check_list_bucket_and_prefix(sys_dirs: &SysDirs, bucket: &str, prefix: &str) -> Result<()> {
    check_bucket_name(sys_dirs, bucket)?;

    // Validates object prefix validity after bucket exists.
    if !is_valid_object_prefix(prefix) {
        return Err(ObjectNameInvalid { bucket: bucket.to_string(), object: prefix.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

// Checks for all ListObjects arguments validity.
pub fn check_list_objs_args(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, prefix: &str, _marker: &str) -> Result<()> {
    check_list_bucket_and_prefix(sys_dirs, bucket, prefix)
}

// Checks for all ListMultipartUploads arguments validity.
pub fn check_list_multipart_args(sys_dirs: &SysDirs, bucket: &str, prefix: &str, key_marker: &str, upload_id_marker: &str) -> Result<()> {
    check_list_bucket_and_prefix(sys_dirs, bucket, prefix)?;
    // S3 ignores upload-id-marker when key-marker is absent.
    if upload_id_marker.is_empty() || key_marker.is_empty() {
        return Ok(());
    }
    if has_suffix(key_marker, SLASH_SEPARATOR) {
        return Err(InvalidUploadIDKeyCombination {
            upload_id_marker: upload_id_marker.to_string(),
            key_marker: key_marker.to_string(),
        }
        .into());
    }
    if base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(upload_id_marker).is_err() {
        return Err(MalformedUploadID { upload_id: upload_id_marker.to_string() }.into());
    }
    if multipart_marker_time(upload_id_marker).is_none() {
        return Err(InvalidArgument {
            bucket: bucket.to_string(),
            object: key_marker.to_string(),
            err: Some(anyhow!("upload-id-marker must contain a native multipart upload ID").into()), ..Default::default()
        }
        .into());
    }
    Ok(())
}

// Checks for NewMultipartUpload arguments validity, also validates if bucket exists.
pub fn check_new_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_object_args(ctx, sys_dirs, bucket, object)
}

pub fn check_multipart_object_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    let error = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(upload_id);
    if error.is_err() {
        return Err(MalformedUploadID {
            upload_id: upload_id.to_string(),
        }
        .into());
    }
    check_object_args(ctx, sys_dirs, bucket, object)
}

// Checks for PutObjectPart arguments validity, also validates if bucket exists.
pub fn check_put_object_part_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks for ListParts arguments validity, also validates if bucket exists.
pub fn check_list_parts_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks for CompleteMultipartUpload arguments validity, also validates if bucket exists.
pub fn check_complete_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks for AbortMultipartUpload arguments validity, also validates if bucket exists.
pub fn check_abort_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks Object arguments validity.
pub fn check_object_args(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_name(sys_dirs, bucket)?;

    check_object_name_for_length_and_slash(bucket, object)?;

    // Validates object name validity after bucket exists.
    if !is_valid_object_name(object) {
        return Err(ObjectNameInvalid {
            bucket: bucket.to_string(),
            object: object.to_string(),
            ..Default::default()
        }
        .into());
    }

    Ok(())
}

// Checks for PutObject arguments validity.
pub fn check_put_object_args(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_name(sys_dirs, bucket)?;

    check_object_name_for_length_and_slash(bucket, object)?;
    if object.is_empty() || !is_valid_object_prefix(object) {
        return Err(ObjectNameInvalid {
            bucket: bucket.to_string(),
            object: object.to_string(),
            ..Default::default()
        }
        .into());
    }
    Ok(())
}

/// The time inside the upload id a listing is continued from: the time is part of the immutable id, so a removed marker
/// still identifies the same ordering boundary.
pub fn multipart_marker_time(upload_id: &str) -> Option<Timestamp> {
    let layout = V1Layout::default();
    let name = layout.upload_of(upload_id).ok().flatten()?;
    layout.upload_started_ns(&name).map(|nanos| Timestamp::from_secs_nanos(0, nanos))
}
