use anyhow::anyhow;
use crate::prelude::Result;
use crate::internal::s3select::select::ScanRangeArgs;

/// The part of the object a request reads: from an offset, the last bytes, or a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanRange {
    /// from the byte `start` to the end
    From(u64),
    /// the last `length` bytes
    Suffix(u64),
    /// the bytes `start..=end`
    Between { start: u64, end: u64 },
}

impl ScanRange {
/// Validate the scan range of a request.
    pub(crate) fn new(args: ScanRangeArgs) -> Result<ScanRange> {
        match (args.start, args.end) {
            // This parameter is optional, but when specified, it must not be empty.
            // Ref: https://docs.aws.amazon.com/AmazonS3/latest/API/API_SelectObjectContent.html#AmazonS3-SelectObjectContent-request-ScanRange
            (None, None) => Err(anyhow!("ScanRange: No Start or End specified")),
            (Some(start), None) => Ok(ScanRange::From(start)),
            (None, Some(end)) => Ok(ScanRange::Suffix(end)),
            (Some(start), Some(end)) if start > end => Err(anyhow!("ScanRange: Start cannot be after end")),
            (Some(start), Some(end)) => Ok(ScanRange::Between { start, end }),
        }
    }

/// StartLen returns start offset plus length from range (a negative offset counts from the end, a length of -1
    /// reads to the end).
    pub(crate) fn start_len(&self) -> Result<(i64, i64)> {
        match *self {
            ScanRange::From(start) => {
                let start = start as i64;
                if start < 0 {
                    return Err(anyhow!("ScanRange: Start after EOF"));
                }
                Ok((start, -1))
            }
            ScanRange::Suffix(length) => {
                let length = length as i64;
                if length < 0 {
                    return Err(anyhow!("ScanRange: End bigger than file"));
                }
                Ok((-length, -1))
            }
            ScanRange::Between { start, end } => Ok((start as i64, (end as i64).wrapping_sub(start as i64).wrapping_add(1))),
        }
    }
}
