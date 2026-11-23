//! The messages and the identity of the object layer errors, and the byte ranges of a request.

macro_rules! says {
    ($name:ident, $text:expr) => {
        assert_eq!($name { bucket: "bucket".into(), object: "object".into(), version_id: "version".into(), err: None }.to_string(), $text)
    };
}

mod object_error;
mod range_header;
mod constants;

use object_error::{range};
use constants::{DISK};
