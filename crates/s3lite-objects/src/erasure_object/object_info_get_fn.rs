use crate::*;

// Sentinel errors are called as `errFoo()`; `[]error` is `Vec<Option<Error>>`; the zero time is
// `s3lite_time::Timestamp::default()`.
pub type ObjectInfoGetFn = GetObjectInfoFn;
