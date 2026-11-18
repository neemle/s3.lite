//! The `x-amz-copy-source-range` of UploadPartCopy: only `bytes=first-last` with zero-based offsets (no suffix ranges), and
//! the check of the range against the size of the source.
use s3lite_services::cmd::ErrorCodeMapExt;
use s3lite_types::cmd::{parse_request_range_spec, HTTPRangeSpec};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::api_errors::{ERROR_CODES, APIError, ERR_INVALID_COPY_PART_RANGE, ERR_INVALID_COPY_PART_RANGE_SOURCE};

/// The range of the request: none, a valid range, or the reason it is refused (reported once the source is known to exist).
pub(crate) struct Range {
    pub spec: Option<HTTPRangeSpec>,
    pub failure: Option<APIError>,
}

impl Range {
    /// A header that is present but empty is an invalid range; an absent one means the whole object.
    pub(crate) fn parse(header: Option<&str>) -> Range {
        let Some(value) = header else { return Range { spec: None, failure: None } };
        match parse_spec(value) {
            Ok(spec) => Range { spec: Some(spec), failure: None },
            Err(error) => Range { spec: None, failure: Some(failure_of(&error)) },
        }
    }

    /// The range must lie inside the source.
    pub(crate) fn check(&self, size: i64) -> Result<(), APIError> {
        match self.spec.as_ref() {
            Some(rs) if rs.is_suffix_length || rs.start >= size || rs.end >= size => {
                Err(failure_of(&anyhow::Error::new(RequestError::InvalidRangeSource)))
            }
            _ => Ok(()),
        }
    }
}

fn parse_spec(value: &str) -> anyhow::Result<HTTPRangeSpec> {
    if value.is_empty() {
        return Err(anyhow::Error::new(RequestError::InvalidRange));
    }
    let rs = parse_request_range_spec(value)?;
    if rs.is_suffix_length || rs.start < 0 || rs.end < 0 {
        return Err(anyhow::Error::new(RequestError::InvalidRange));
    }
    Ok(rs)
}

/// The S3 error of a range failure (the text of an unknown failure travels as the description).
fn failure_of(err: &anyhow::Error) -> APIError {
    if s3lite_errkit::has(err, &RequestError::InvalidRange) {
        return ERROR_CODES.to_api_err(ERR_INVALID_COPY_PART_RANGE);
    }
    let mut api = ERROR_CODES.to_api_err(ERR_INVALID_COPY_PART_RANGE_SOURCE);
    if !s3lite_errkit::has(err, &RequestError::InvalidRangeSource) {
        api.description = err.to_string();
    }
    api
}

#[cfg(test)]
mod tests {
    use super::Range;

    #[test]
    fn needs_explicit_first_and_last_bytes() {
        let range = Range::parse(Some("bytes=3-10"));
        assert!(range.failure.is_none() && range.spec.is_some());
        assert!(range.check(11).is_ok());
        assert!(range.check(10).is_err(), "last byte beyond the source object");
        assert!(Range::parse(Some("bytes=-5")).failure.is_some(), "suffix ranges are rejected");
        assert!(Range::parse(Some("")).failure.is_some(), "a present but empty header is invalid");
    }

    #[test]
    fn no_range_copies_the_whole_source() {
        let range = Range::parse(None);
        assert!(range.spec.is_none() && range.failure.is_none());
        assert!(range.check(0).is_ok());
    }
}
