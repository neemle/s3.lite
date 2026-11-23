//! PORT OF go-src/cmd/httprange.go (197 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::object_api_errors::InvalidRange;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

pub(crate) const BYTE_RANGE_PREFIX: &str = "bytes=";

// HTTPRangeSpec represents a range specification as supported by S3 GET
// object request.
//
// Case 1: Not present -> represented by a nil RangeSpec
// Case 2: bytes=1-10 (absolute start and end offsets) -> RangeSpec{false, 1, 10}
// Case 3: bytes=10- (absolute start offset with end offset unspecified) -> RangeSpec{false, 10, -1}
// Case 4: bytes=-30 (suffix length specification) -> RangeSpec{true, -30, -1}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HTTPRangeSpec {
    // Does the range spec refer to a suffix of the object?
    pub is_suffix_length: bool,

    // Start and end offset specified in range spec
    pub start: i64,
    pub end: i64,
}

// NOTE(port): Go methods have a *HTTPRangeSpec receiver that may be nil; here they are
// implemented on Option<HTTPRangeSpec> (nil == None) via this trait.
pub trait HTTPRangeSpecMethods {
    fn get_length(&self, resource_size: i64) -> Result<i64>;
    fn get_offset_length(&self, resource_size: i64) -> Result<(i64, i64)>;
    fn string(&self, resource_size: i64) -> String;
    fn to_header(&self) -> Result<String>;
}

impl HTTPRangeSpecMethods for Option<HTTPRangeSpec> {
    // GetLength - get length of range
    fn get_length(&self, resource_size: i64) -> Result<i64> {
        if resource_size < 0 {
            return Err(anyhow!("Resource size cannot be negative"));
        }
        let Some(range) = self else {
            return Ok(resource_size);
        };
        if range.is_suffix_length {
            let specified_len = -range.start;
            return Ok(std::cmp::min(specified_len, resource_size));
        }
        if range.start >= resource_size {
            return Err(InvalidRange {
                offset_begin: range.start,
                offset_end: range.end,
                resource_size: resource_size,
            }.into());
        }
        if range.end > -1 {
            let end = std::cmp::min(range.end, resource_size - 1);
            return Ok(end - range.start + 1);
        }
        if range.end == -1 {
            return Ok(resource_size - range.start);
        }
        Err(anyhow!("Unexpected range specification case"))
    }

    // GetOffsetLength computes the start offset and length of the range
    // given the size of the resource
    fn get_offset_length(&self, resource_size: i64) -> Result<(i64, i64)> {
        let Some(range) = self else {
            // No range specified, implies whole object.
            return Ok((0, resource_size));
        };

        let length = self.get_length(resource_size)?;

        let mut start = range.start;
        if range.is_suffix_length {
            start = std::cmp::max(resource_size + range.start, 0);
        }
        Ok((start, length))
    }

    // String returns stringified representation of range for a particular resource size.
    fn string(&self, resource_size: i64) -> String {
        if self.is_none() {
            return String::new();
        }
        let Ok((off, length)) = self.get_offset_length(resource_size) else {
            return String::new();
        };
        format!("{}-{}", off, off + length - 1)
    }

    // ToHeader returns the Range header value.
    fn to_header(&self) -> Result<String> {
        let Some(range) = self else {
            return Ok(String::new());
        };
        let mut start = (range.start as isize).to_string();
        let mut end = (range.end as isize).to_string();
        if range.start >= 0 && range.end >= 0 {
            if range.start > range.end {
                return Err(anyhow::Error::new(RequestError::InvalidRange));
            }
        } else if range.is_suffix_length {
            end = ((range.start * -1) as isize).to_string();
            start = String::new();
        } else if range.start > -1 {
            end = String::new();
        } else {
            return Err(anyhow!("does not have valid range value"));
        }
        Ok(format!("bytes={}-{}", start, end))
    }
}

// BytePosition - which end of a byte range a position string belongs to.
#[derive(Clone, Copy)]
enum BytePosition {
    First,
    Last,
}

impl BytePosition {
    fn name(self) -> &'static str {
        match self {
            BytePosition::First => "first",
            BytePosition::Last => "last",
        }
    }
}

// parseBytePosition - parses one end of a byte range, -1 when it is empty (unspecified).
fn parse_byte_position(position: &str, range_string: &str, which: BytePosition) -> Result<i64> {
    // Convert the position only if its not empty.
    if position.is_empty() {
        return Ok(-1);
    }
    if position.as_bytes()[0] == b'+' {
        return Err(anyhow!("Byte position ('{}') must not have a sign", position));
    }
    let Ok(value) = position.parse::<i64>() else {
        return Err(anyhow!("'{}' does not have a valid {} byte position value", range_string, which.name()));
    };
    if value < 0 {
        // The first '-' of the range separates the positions, so only the last position can carry a minus sign.
        return Err(anyhow!("Last byte position is negative ('{}')", value));
    }
    Ok(value)
}

// Parse a HTTP range header value into a HTTPRangeSpec
pub fn parse_request_range_spec(range_string: &str) -> Result<HTTPRangeSpec> {
    // Return error if given range string doesn't start with byte range prefix.
    if !range_string.starts_with(BYTE_RANGE_PREFIX) {
        return Err(anyhow!("'{}' does not start with '{}'", range_string, BYTE_RANGE_PREFIX));
    }

    // Trim byte range prefix.
    let byte_range_string = range_string.strip_prefix(BYTE_RANGE_PREFIX).unwrap_or(range_string);

    // Check if range string contains delimiter '-', else return error. eg. "bytes=8"
    let Some(sep_index) = byte_range_string.find('-') else {
        return Err(anyhow!("'{}' does not have a valid range value", range_string));
    };

    let offset_begin = parse_byte_position(&byte_range_string[..sep_index], range_string, BytePosition::First)?;
    let offset_end = parse_byte_position(&byte_range_string[sep_index + 1..], range_string, BytePosition::Last)?;
    if offset_begin > -1 && offset_end > -1 {
        if offset_begin > offset_end {
            return Err(anyhow::Error::new(RequestError::InvalidRange));
        }
        Ok(HTTPRangeSpec { is_suffix_length: false, start: offset_begin, end: offset_end })
    } else if offset_begin > -1 {
        Ok(HTTPRangeSpec { is_suffix_length: false, start: offset_begin, end: -1 })
    } else if offset_end > -1 {
        if offset_end == 0 {
            return Err(anyhow::Error::new(RequestError::InvalidRange));
        }
        Ok(HTTPRangeSpec { is_suffix_length: true, start: -offset_end, end: -1 })
    } else {
        // rangeString contains first and last byte positions missing. eg. "bytes=-"
        Err(anyhow!("'{}' does not have valid range value", range_string))
    }
}
