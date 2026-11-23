use crate::prelude::Result;
use crate::internal::ioutil::IoReadCloser;

/// ObjectSegmentReaderFn is a function that returns a reader for a contiguous
/// suffix segment of an object starting at the given (non-negative) offset.
pub(crate) type ObjectSegmentReaderFn = Box<dyn Fn(i64) -> Result<Box<dyn IoReadCloser + Send>> + Send + Sync>;
