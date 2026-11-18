//! PORT OF go-src/cmd/object-api-input-checks.go (183 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::domain::kernel::bucketname;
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
pub(crate) fn check_del_obj_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_bucket_and_object_names(ctx, sys_dirs, bucket, object)
}

// Checks bucket and object name validity, returns nil if both are valid.
pub(crate) fn check_bucket_and_object_names(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys_dirs.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
    }
    // Verify if object is valid.
    if object.is_empty() {
        return Err(ObjectNameInvalid { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
    }
    if !is_valid_object_prefix(object) {
        return Err(ObjectNameInvalid { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

// Checks for all ListObjects arguments validity.
pub(crate) fn check_list_objs_args(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, prefix: &str, _marker: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys_dirs.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
    }

    // Validates object prefix validity after bucket exists.
    if !is_valid_object_prefix(prefix) {
        return Err(ObjectNameInvalid {
            bucket: bucket.to_string(),
            object: prefix.to_string(),
            ..Default::default()
        }
        .into());
    }
    Ok(())
}

// Checks for all ListMultipartUploads arguments validity.
pub(crate) fn check_list_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, prefix: &str, key_marker: &str, upload_id_marker: &str, _delimiter: &str) -> Result<()> {
    check_list_objs_args(ctx, sys_dirs, bucket, prefix, key_marker)?;
    // S3 ignores upload-id-marker when key-marker is absent.
    if !upload_id_marker.is_empty() && !key_marker.is_empty() {
        if has_suffix(key_marker, SLASH_SEPARATOR) {
            return Err(InvalidUploadIDKeyCombination {
                upload_id_marker: upload_id_marker.to_string(),
                key_marker: key_marker.to_string(),
            }
            .into());
        }
        let error = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(upload_id_marker);
        if error.is_err() {
            return Err(MalformedUploadID {
                upload_id: upload_id_marker.to_string(),
            }
            .into());
        }
        if multipart_marker_time(upload_id_marker).is_none() {
            return Err(InvalidArgument {
                bucket: bucket.to_string(),
                object: key_marker.to_string(),
                err: Some(anyhow!("upload-id-marker must contain a native multipart upload ID").into()), ..Default::default()
            }
            .into());
        }
    }
    Ok(())
}

// Checks for NewMultipartUpload arguments validity, also validates if bucket exists.
pub(crate) fn check_new_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    check_object_args(ctx, sys_dirs, bucket, object)
}

pub(crate) fn check_multipart_object_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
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
pub(crate) fn check_put_object_part_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks for ListParts arguments validity, also validates if bucket exists.
pub(crate) fn check_list_parts_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks for CompleteMultipartUpload arguments validity, also validates if bucket exists.
pub(crate) fn check_complete_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks for AbortMultipartUpload arguments validity, also validates if bucket exists.
pub(crate) fn check_abort_multipart_args(ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
    check_multipart_object_args(ctx, sys_dirs, bucket, object, upload_id)
}

// Checks Object arguments validity.
pub(crate) fn check_object_args(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys_dirs.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
    }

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
pub(crate) fn check_put_object_args(_ctx: &Ctx, sys_dirs: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys_dirs.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
    }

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
