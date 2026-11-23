//! Storage REST `/rfile`: the declared length never sizes the answer buffer on its own.
//!
//! Before the fix `length=5368709120` against a file of a few bytes made the node reserve 5 GiB (the only guard was a
//! 5 GiB ceiling). `planReadFile` is the decision the handler takes after it has looked at the file.
use anyhow::anyhow;
use s3lite_api::cmd::{MAX_READ_FILE_LENGTH, configured_max_read_file_length, plan_read_file};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_types::domain::types::RequestError;

const GIB: i64 = 1 << 30;

fn kind(err: &anyhow::Error) -> Option<std::io::ErrorKind> {
    err.downcast_ref::<std::io::Error>().map(std::io::Error::kind)
}

#[test]
fn a_declared_length_far_beyond_the_file_is_an_unexpected_eof_and_reserves_nothing() {
    for length in [5 * GIB, 5 * GIB - 1, i64::MAX, 1 << 20] {
        let error = plan_read_file(0, length, 12, 5 * GIB).unwrap_err();
        let over_cap = length > 5 * GIB;
        if over_cap {
            assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{length}: {error:?}");
        } else {
            assert_eq!(kind(&error), Some(std::io::ErrorKind::UnexpectedEof), "{length}: {error:?}");
        }
    }
}

#[test]
fn offset_plus_length_cannot_overflow_into_a_small_number() {
    let error = plan_read_file(i64::MAX - 5, 100, 1000, i64::MAX).unwrap_err();
    assert_eq!(kind(&error), Some(std::io::ErrorKind::UnexpectedEof), "{error:?}");
}

#[test]
fn negative_arguments_are_invalid() {
    for (offset, length) in [(-1, 10), (0, -1), (i64::MIN, i64::MIN)] {
        let error = plan_read_file(offset, length, 100, GIB).unwrap_err();
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{offset} {length}");
    }
}

#[test]
fn the_configurable_ceiling_applies_even_to_a_file_that_is_big_enough() {
    assert!(plan_read_file(0, 11 << 20, 1 << 30, 10 << 20).is_err());
    assert_eq!(plan_read_file(0, 10 << 20, 1 << 30, 10 << 20).unwrap(), 10 << 20);
}

#[test]
fn legitimate_ranges_reserve_exactly_what_they_ask_for() {
    for (offset, length, size) in [(0, 0, 0), (0, 1, 1), (0, 100, 100), (40, 60, 100), (10 << 20, 1 << 20, 11 << 20)] {
        assert_eq!(plan_read_file(offset, length, size, 5 * GIB).unwrap(), length as usize, "{offset}+{length}/{size}");
    }
    // one byte past the end is refused
    assert!(plan_read_file(40, 61, 100, 5 * GIB).is_err());
}

#[test]
fn the_default_ceiling_is_the_largest_s3_part() {
    // the environment override is read once per process; the tests do not set it
    assert!(configured_max_read_file_length() > 0);
    assert_eq!(MAX_READ_FILE_LENGTH, 5 * GIB);
}
