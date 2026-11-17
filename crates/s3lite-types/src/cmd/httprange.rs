//! PORT OF go-src/cmd/httprange.go (197 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
        if resourceSize < 0 {
            return Err(anyhow!("Resource size cannot be negative"));
        }
        let Some(h) = self else {
            return Ok(resourceSize);
        };
        if h.IsSuffixLength {
            let specifiedLen = -h.Start;
            return Ok(std::cmp::min(specifiedLen, resourceSize));
        }
        if h.Start >= resourceSize {
            return Err(InvalidRange {
                OffsetBegin: h.Start,
                OffsetEnd: h.End,
                ResourceSize: resourceSize,
            }.into());
        }
        if h.End > -1 {
            let end = std::cmp::min(h.End, resourceSize - 1);
            return Ok(end - h.Start + 1);
        }
        if h.End == -1 {
            return Ok(resourceSize - h.Start);
        }
        Err(anyhow!("Unexpected range specification case"))
    }

    // GetOffsetLength computes the start offset and length of the range
    // given the size of the resource
    fn GetOffsetLength(&self, resourceSize: i64) -> Result<(i64, i64)> {
        let Some(h) = self else {
            // No range specified, implies whole object.
            return Ok((0, resourceSize));
        };

        let length = self.GetLength(resourceSize)?;

        let mut start = h.Start;
        if h.IsSuffixLength {
            start = std::cmp::max(resourceSize + h.Start, 0);
        }
        Ok((start, length))
    }

    // String returns stringified representation of range for a particular resource size.
    fn String(&self, resourceSize: i64) -> String {
        if self.is_none() {
            return String::new();
        }
        let Ok((off, length)) = self.GetOffsetLength(resourceSize) else {
            return String::new();
        };
        format!("{}-{}", off, off + length - 1)
    }

    // ToHeader returns the Range header value.
    fn ToHeader(&self) -> Result<String> {
        let Some(h) = self else {
            return Ok(String::new());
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

    fn capitalizedName(self) -> &'static str {
        match self {
            BytePosition::First => "First",
            BytePosition::Last => "Last",
        }
    }
}

// parseBytePosition - parses one end of a byte range, -1 when it is empty (unspecified).
fn parseBytePosition(position: &str, rangeString: &str, which: BytePosition) -> Result<i64> {
    // Convert the position only if its not empty.
    if position.is_empty() {
        return Ok(-1);
    }
    if position.as_bytes()[0] == b'+' {
        return Err(anyhow!("Byte position ('{}') must not have a sign", position));
    }
    let Ok(value) = position.parse::<i64>() else {
        return Err(anyhow!("'{}' does not have a valid {} byte position value", rangeString, which.name()));
    };
    if value < 0 {
        return Err(anyhow!("{} byte position is negative ('{}')", which.capitalizedName(), value));
    }
    Ok(value)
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
    let Some(sepIndex) = byteRangeString.find('-') else {
        return Err(anyhow!("'{}' does not have a valid range value", rangeString));
    };

    let offsetBegin = parseBytePosition(&byteRangeString[..sepIndex], rangeString, BytePosition::First)?;
    let offsetEnd = parseBytePosition(&byteRangeString[sepIndex + 1..], rangeString, BytePosition::Last)?;
    if offsetBegin > -1 && offsetEnd > -1 {
        if offsetBegin > offsetEnd {
            return Err(anyhow::Error::new(RequestError::InvalidRange));
        }
        Ok(HTTPRangeSpec { IsSuffixLength: false, Start: offsetBegin, End: offsetEnd })
    } else if offsetBegin > -1 {
        Ok(HTTPRangeSpec { IsSuffixLength: false, Start: offsetBegin, End: -1 })
    } else if offsetEnd > -1 {
        if offsetEnd == 0 {
            return Err(anyhow::Error::new(RequestError::InvalidRange));
        }
        Ok(HTTPRangeSpec { IsSuffixLength: true, Start: -offsetEnd, End: -1 })
    } else {
        // rangeString contains first and last byte positions missing. eg. "bytes=-"
        Err(anyhow!("'{}' does not have valid range value", rangeString))
    }
}
