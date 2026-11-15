//! PORT OF go-src/cmd/httprange.go (197 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

pub const byteRangePrefix: &str = "bytes=";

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
    pub IsSuffixLength: bool,

    // Start and end offset specified in range spec
    pub Start: i64,
    pub End: i64,
}

// NOTE(port): Go methods have a *HTTPRangeSpec receiver that may be nil; here they are
// implemented on Option<HTTPRangeSpec> (nil == None) via this trait.
pub trait HTTPRangeSpecMethods {
    fn GetLength(&self, resourceSize: i64) -> Result<i64>;
    fn GetOffsetLength(&self, resourceSize: i64) -> Result<(i64, i64)>;
    fn String(&self, resourceSize: i64) -> String;
    fn ToHeader(&self) -> Result<String>;
}

impl HTTPRangeSpecMethods for Option<HTTPRangeSpec> {
    // GetLength - get length of range
    fn GetLength(&self, resourceSize: i64) -> Result<i64> {
        let h = self;
        let mut rangeLength: i64;
        if resourceSize < 0 {
            return Err(anyhow!("Resource size cannot be negative"));
        } else if h.is_none() {
            rangeLength = resourceSize;
        } else if h.as_ref().unwrap().IsSuffixLength {
            let h = h.as_ref().unwrap();
            let specifiedLen = -h.Start;
            rangeLength = std::cmp::min(specifiedLen, resourceSize);
        } else if h.as_ref().unwrap().Start >= resourceSize {
            let h = h.as_ref().unwrap();
            return Err(InvalidRange {
                OffsetBegin: h.Start,
                OffsetEnd: h.End,
                ResourceSize: resourceSize,
            }.into());
        } else if h.as_ref().unwrap().End > -1 {
            let h = h.as_ref().unwrap();
            let mut end = h.End;
            if resourceSize <= end {
                end = resourceSize - 1;
            }
            rangeLength = end - h.Start + 1;
        } else if h.as_ref().unwrap().End == -1 {
            let h = h.as_ref().unwrap();
            rangeLength = resourceSize - h.Start;
        } else {
            return Err(anyhow!("Unexpected range specification case"));
        }

        return Ok(rangeLength);
    }

    // GetOffsetLength computes the start offset and length of the range
    // given the size of the resource
    fn GetOffsetLength(&self, resourceSize: i64) -> Result<(i64, i64)> {
        let h = match self {
            None => {
                // No range specified, implies whole object.
                return Ok((0, resourceSize));
            }
            Some(h) => h,
        };

        let length = self.GetLength(resourceSize)?;

        let mut start = h.Start;
        if h.IsSuffixLength {
            start = std::cmp::max(resourceSize + h.Start, 0);
        }
        return Ok((start, length));
    }

    // String returns stringified representation of range for a particular resource size.
    fn String(&self, resourceSize: i64) -> String {
        if self.is_none() {
            return String::new();
        }
        let (off, length) = match self.GetOffsetLength(resourceSize) {
            Ok(v) => v,
            Err(_) => return String::new(),
        };
        return format!("{}-{}", off, off + length - 1);
    }

    // ToHeader returns the Range header value.
    fn ToHeader(&self) -> Result<String> {
        let h = match self {
            None => return Ok(String::new()),
            Some(h) => h,
        };
        let mut start = (h.Start as isize).to_string();
        let mut end = (h.End as isize).to_string();
        if h.Start >= 0 && h.End >= 0 {
            if h.Start > h.End {
                return Err(anyhow::Error::new(RequestError::InvalidRange));
            }
        } else if h.IsSuffixLength {
            end = ((h.Start * -1) as isize).to_string();
            start = String::new();
        } else if h.Start > -1 {
            end = String::new();
        } else {
            return Err(anyhow!("does not have valid range value"));
        }
        return Ok(format!("bytes={}-{}", start, end));
    }
}

// Parse a HTTP range header value into a HTTPRangeSpec
pub fn parseRequestRangeSpec(rangeString: &str) -> Result<HTTPRangeSpec> {
    // Return error if given range string doesn't start with byte range prefix.
    if !rangeString.starts_with(byteRangePrefix) {
        return Err(anyhow!("'{}' does not start with '{}'", rangeString, byteRangePrefix));
    }

    // Trim byte range prefix.
    let byteRangeString = rangeString.strip_prefix(byteRangePrefix).unwrap_or(rangeString);

    // Check if range string contains delimiter '-', else return error. eg. "bytes=8"
    let sepIndex = match byteRangeString.find('-') {
        None => return Err(anyhow!("'{}' does not have a valid range value", rangeString)),
        Some(i) => i,
    };

    let offsetBeginString = &byteRangeString[..sepIndex];
    let mut offsetBegin: i64 = -1;
    // Convert offsetBeginString only if its not empty.
    if offsetBeginString.len() > 0 {
        if offsetBeginString.as_bytes()[0] == b'+' {
            return Err(anyhow!("Byte position ('{}') must not have a sign", offsetBeginString));
        }
        match offsetBeginString.parse::<i64>() {
            Err(_) => return Err(anyhow!("'{}' does not have a valid first byte position value", rangeString)),
            Ok(v) => offsetBegin = v,
        }
        if offsetBegin < 0 {
            return Err(anyhow!("First byte position is negative ('{}')", offsetBegin));
        }
    }

    let offsetEndString = &byteRangeString[sepIndex + 1..];
    let mut offsetEnd: i64 = -1;
    // Convert offsetEndString only if its not empty.
    if offsetEndString.len() > 0 {
        if offsetEndString.as_bytes()[0] == b'+' {
            return Err(anyhow!("Byte position ('{}') must not have a sign", offsetEndString));
        }
        match offsetEndString.parse::<i64>() {
            Err(_) => return Err(anyhow!("'{}' does not have a valid last byte position value", rangeString)),
            Ok(v) => offsetEnd = v,
        }
        if offsetEnd < 0 {
            return Err(anyhow!("Last byte position is negative ('{}')", offsetEnd));
        }
    }

    if offsetBegin > -1 && offsetEnd > -1 {
        if offsetBegin > offsetEnd {
            return Err(anyhow::Error::new(RequestError::InvalidRange));
        }
        return Ok(HTTPRangeSpec { IsSuffixLength: false, Start: offsetBegin, End: offsetEnd });
    } else if offsetBegin > -1 {
        return Ok(HTTPRangeSpec { IsSuffixLength: false, Start: offsetBegin, End: -1 });
    } else if offsetEnd > -1 {
        if offsetEnd == 0 {
            return Err(anyhow::Error::new(RequestError::InvalidRange));
        }
        return Ok(HTTPRangeSpec { IsSuffixLength: true, Start: -offsetEnd, End: -1 });
    } else {
        // rangeString contains first and last byte positions missing. eg. "bytes=-"
        return Err(anyhow!("'{}' does not have valid range value", rangeString));
    }
}
