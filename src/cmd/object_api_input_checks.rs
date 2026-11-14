//! PORT OF go-src/cmd/object-api-input-checks.go (183 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use base64::Engine as _;
use crate::minio_go::pkg::s3utils;
use crate::vendor::context::{self, Context};
use crate::vendor::errors;

// Checks on CopyObject arguments, bucket and object.
pub fn checkCopyObjArgs(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    checkBucketAndObjectNames(ctx, bucket, object)
}

// Checks on GetObject arguments, bucket and object.
pub fn checkGetObjArgs(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    checkBucketAndObjectNames(ctx, bucket, object)
}

// Checks on DeleteObject arguments, bucket and object.
pub fn checkDelObjArgs(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    checkBucketAndObjectNames(ctx, bucket, object)
}

// Checks bucket and object name validity, returns nil if both are valid.
pub fn checkBucketAndObjectNames(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !isMinioMetaBucketName(bucket) && s3utils::CheckValidBucketNameStrict(bucket).is_err() {
        return Err(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() }.into());
    }
    // Verify if object is valid.
    if object.len() == 0 {
        return Err(ObjectNameInvalid { Bucket: bucket.to_string(), Object: object.to_string(), ..Default::default() }.into());
    }
    if !IsValidObjectPrefix(object) {
        return Err(ObjectNameInvalid { Bucket: bucket.to_string(), Object: object.to_string(), ..Default::default() }.into());
    }
    if std::env::consts::OS == globalWindowsOSName && object.contains("\\") {
        // Objects cannot be contain \ in Windows and is listed as `Characters to Avoid`.
        return Err(ObjectNameInvalid { Bucket: bucket.to_string(), Object: object.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

// Checks for all ListObjects arguments validity.
pub fn checkListObjsArgs(ctx: &Context, bucket: &str, prefix: &str, marker: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !isMinioMetaBucketName(bucket) && s3utils::CheckValidBucketNameStrict(bucket).is_err() {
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
pub fn checkListMultipartArgs(ctx: &Context, bucket: &str, prefix: &str, keyMarker: &str, uploadIDMarker: &str, delimiter: &str) -> Result<()> {
    checkListObjsArgs(ctx, bucket, prefix, keyMarker)?;
    // S3 ignores upload-id-marker when key-marker is absent.
    if uploadIDMarker != "" && keyMarker != "" {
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
        if let None = multipartMarkerTime(uploadIDMarker) {
            return Err(InvalidArgument {
                Bucket: bucket.to_string(),
                Object: keyMarker.to_string(),
                Err: Some(anyhow!("upload-id-marker must contain a native multipart upload ID")), ..Default::default()
            }
            .into());
        }
    }
    Ok(())
}

// Checks for NewMultipartUpload arguments validity, also validates if bucket exists.
pub fn checkNewMultipartArgs(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    checkObjectArgs(ctx, bucket, object)
}

pub fn checkMultipartObjectArgs(ctx: &Context, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    let err = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(uploadID);
    if err.is_err() {
        return Err(MalformedUploadID {
            UploadID: uploadID.to_string(),
        }
        .into());
    }
    checkObjectArgs(ctx, bucket, object)
}

// Checks for PutObjectPart arguments validity, also validates if bucket exists.
pub fn checkPutObjectPartArgs(ctx: &Context, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, bucket, object, uploadID)
}

// Checks for ListParts arguments validity, also validates if bucket exists.
pub fn checkListPartsArgs(ctx: &Context, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, bucket, object, uploadID)
}

// Checks for CompleteMultipartUpload arguments validity, also validates if bucket exists.
pub fn checkCompleteMultipartArgs(ctx: &Context, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, bucket, object, uploadID)
}

// Checks for AbortMultipartUpload arguments validity, also validates if bucket exists.
pub fn checkAbortMultipartArgs(ctx: &Context, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
    checkMultipartObjectArgs(ctx, bucket, object, uploadID)
}

// Checks Object arguments validity.
pub fn checkObjectArgs(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !isMinioMetaBucketName(bucket) && s3utils::CheckValidBucketNameStrict(bucket).is_err() {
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
pub fn checkPutObjectArgs(ctx: &Context, bucket: &str, object: &str) -> Result<()> {
    // Verify if bucket is valid.
    if !isMinioMetaBucketName(bucket) && s3utils::CheckValidBucketNameStrict(bucket).is_err() {
        return Err(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() }.into());
    }

    checkObjectNameForLengthAndSlash(bucket, object)?;
    if object.len() == 0 || !IsValidObjectPrefix(object) {
        return Err(ObjectNameInvalid {
            Bucket: bucket.to_string(),
            Object: object.to_string(),
            ..Default::default()
        }
        .into());
    }
    Ok(())
}
