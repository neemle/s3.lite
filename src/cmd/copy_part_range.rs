//! PORT OF go-src/cmd/copy-part-range.go (72 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::vendor::errors; // Go stdlib errors: Is
use crate::vendor::net_url as url; // net/url
use crate::vendor::context::Context;

/// Writes S3 compatible copy part range error.
pub fn writeCopyPartErr(ctx: &Context, w: &mut dyn xhttp::ResponseWriter, err: &Error, url: &url::URL) {
    if s3lite_errkit::has(err, &RequestError::InvalidRange) {
        writeErrorResponse(ctx, w, errorCodes.ToAPIErr(ErrInvalidCopyPartRange), url);
        return;
    } else if s3lite_errkit::has(err, &RequestError::InvalidRangeSource) {
        writeErrorResponse(ctx, w, errorCodes.ToAPIErr(ErrInvalidCopyPartRangeSource), url);
        return;
    } else {
        let mut apiErr = errorCodes.ToAPIErr(ErrInvalidCopyPartRangeSource);
        apiErr.Description = err.to_string();
        writeErrorResponse(ctx, w, apiErr, url);
        return;
    }
}

/// Parses x-amz-copy-source-range for CopyObjectPart API. Its behavior
/// is different from regular HTTP range header. It only supports the
/// form `bytes=first-last` where first and last are zero-based byte
/// offsets. See
/// http://docs.aws.amazon.com/AmazonS3/latest/API/mpUploadUploadPartCopy.html
/// for full details. This function treats an empty rangeString as
/// referring to the whole resource.
pub fn parseCopyPartRangeSpec(rangeString: &str) -> Result<Option<HTTPRangeSpec>> {
    let hrange = parseRequestRangeSpec(rangeString)?;
    // NOTE: Go dereferences hrange unconditionally here
    let h = &hrange;
    if h.IsSuffixLength || h.Start < 0 || h.End < 0 {
        return Err(RequestError::InvalidRange.into());
    }
    Ok(Some(hrange))
}

/// checkCopyPartRangeWithSize adds more check to the range string in case of
/// copy object part. This API requires having specific start and end  range values
/// e.g. 'bytes=3-10'. Other use cases will be rejected.
pub fn checkCopyPartRangeWithSize(rs: Option<&HTTPRangeSpec>, resourceSize: i64) -> Result<()> {
    let rs = match rs {
        None => return Ok(()),
        Some(rs) => rs,
    };
    if rs.IsSuffixLength || rs.Start >= resourceSize || rs.End >= resourceSize {
        return Err(RequestError::InvalidRangeSource.into());
    }
    Ok(())
}
