use crate::prelude::Error;

// ObjectErrBuilder - builds the object layer error out of the positional params of toObjectErr
// (bucket, object, version or upload id) and the original error.
pub(super) type ObjectErrBuilder = fn(&[&str], &Error) -> Error;
