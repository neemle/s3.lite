//! PORT OF go-src/cmd/object-api-input-checks.go (183 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::domain::kernel::bucketname;
use s3lite_ctx::Ctx;

// Checks on CopyObject arguments, bucket and object.
pub fn checkCopyObjArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    checkBucketAndObjectNames(ctx, sys, bucket, object)
}

// Checks on GetObject arguments, bucket and object.
pub fn checkGetObjArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    checkBucketAndObjectNames(ctx, sys, bucket, object)
}

// Checks on DeleteObject arguments, bucket and object.
pub(crate) fn checkDelObjArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    checkBucketAndObjectNames(ctx, sys, bucket, object)
}

// Checks bucket and object name validity, returns nil if both are valid.
pub(crate) fn checkBucketAndObjectNames(_ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() }.into());
    }
    // Verify if object is valid.
    if object.is_empty() {
        return Err(ObjectNameInvalid { Bucket: bucket.to_string(), Object: object.to_string(), ..Default::default() }.into());
    }
    if !IsValidObjectPrefix(object) {
        return Err(ObjectNameInvalid { Bucket: bucket.to_string(), Object: object.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

// Checks for all ListObjects arguments validity.
pub(crate) fn checkListObjsArgs(_ctx: &Ctx, sys: &SysDirs, bucket: &str, prefix: &str, _marker: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() }.into());
    }

    // Validates object prefix validity after bucket exists.
    if !IsValidObjectPrefix(prefix) {
        return Err(ObjectNameInvalid {
            Bucket: bucket.to_string(),
            Object: prefix.to_string(),
            ..Default::default()
        }
        .into());
    }
    Ok(())
}

// Checks for all ListMultipartUploads arguments validity.
pub(crate) fn checkListMultipartArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, prefix: &str, keyMarker: &str, uploadIDMarker: &str, _delimiter: &str) -> Result<()> {
    checkListObjsArgs(ctx, sys, bucket, prefix, keyMarker)?;
    // S3 ignores upload-id-marker when key-marker is absent.
    if !uploadIDMarker.is_empty() && !keyMarker.is_empty() {
        if HasSuffix(keyMarker, SlashSeparator) {
            return Err(InvalidUploadIDKeyCombination {
                UploadIDMarker: uploadIDMarker.to_string(),
                KeyMarker: keyMarker.to_string(),
            }
            .into());
        }
        let err = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(uploadIDMarker);
        if err.is_err() {
            return Err(MalformedUploadID {
                UploadID: uploadIDMarker.to_string(),
            }
            .into());
        }
        if multipartMarkerTime(uploadIDMarker).is_none() {
            return Err(InvalidArgument {
                Bucket: bucket.to_string(),
                Object: keyMarker.to_string(),
                Err: Some(anyhow!("upload-id-marker must contain a native multipart upload ID").into()), ..Default::default()
            }
            .into());
        }
    }
    Ok(())
}

// Checks for NewMultipartUpload arguments validity, also validates if bucket exists.
pub(crate) fn checkNewMultipartArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    checkObjectArgs(ctx, sys, bucket, object)
}

pub(crate) fn checkMultipartObjectArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    let err = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(uploadID);
    if err.is_err() {
        return Err(MalformedUploadID {
            UploadID: uploadID.to_string(),
        }
        .into());
    }
    checkObjectArgs(ctx, sys, bucket, object)
}

// Checks for PutObjectPart arguments validity, also validates if bucket exists.
pub(crate) fn checkPutObjectPartArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, sys, bucket, object, uploadID)
}

// Checks for ListParts arguments validity, also validates if bucket exists.
pub(crate) fn checkListPartsArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, sys, bucket, object, uploadID)
}

// Checks for CompleteMultipartUpload arguments validity, also validates if bucket exists.
pub(crate) fn checkCompleteMultipartArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, sys, bucket, object, uploadID)
}

// Checks for AbortMultipartUpload arguments validity, also validates if bucket exists.
pub(crate) fn checkAbortMultipartArgs(ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, sys, bucket, object, uploadID)
}

// Checks Object arguments validity.
pub(crate) fn checkObjectArgs(_ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() }.into());
    }

    checkObjectNameForLengthAndSlash(bucket, object)?;

    // Validates object name validity after bucket exists.
    if !IsValidObjectName(object) {
        return Err(ObjectNameInvalid {
            Bucket: bucket.to_string(),
            Object: object.to_string(),
            ..Default::default()
        }
        .into());
    }

    Ok(())
}

// Checks for PutObject arguments validity.
pub(crate) fn checkPutObjectArgs(_ctx: &Ctx, sys: &SysDirs, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !sys.is_meta_bucket(bucket) && bucketname::validate_strict(bucket).is_err() {
        return Err(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() }.into());
    }

    checkObjectNameForLengthAndSlash(bucket, object)?;
    if object.is_empty() || !IsValidObjectPrefix(object) {
        return Err(ObjectNameInvalid {
            Bucket: bucket.to_string(),
            Object: object.to_string(),
            ..Default::default()
        }
        .into());
    }
    Ok(())
}
