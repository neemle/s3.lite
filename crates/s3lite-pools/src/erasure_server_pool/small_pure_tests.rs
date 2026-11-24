//! The small pure rules of the pool layer: the error of a read that found a delete marker, and the greatest quorum of the pools.
use super::delete_marker::{delete_marker_read_error, maximum_quorum};
use crate::prelude::*;
use crate::*;

#[test]
fn a_read_that_finds_a_delete_marker_fails_as_absent_or_as_not_allowed_and_carries_the_marker() {
    let marker = ObjectInfo { bucket: "bkt".into(), name: "obj".into(), delete_marker: true, ..Default::default() };
    let latest = delete_marker_read_error(ObjectRef::new("bkt", "obj"), "", marker.clone());
    let named = delete_marker_read_error(ObjectRef::new("bkt", "obj"), "v1", marker);
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&latest).is_some(), "{latest:#}");
    assert!(s3lite_errkit::find::<_, MethodNotAllowed>(&named).is_some(), "{named:#}");
}

#[test]
fn the_greatest_quorum_of_the_pools_is_taken_and_the_first_one_stands_for_zero() {
    assert_eq!(maximum_quorum(&[]), 0);
    assert_eq!(maximum_quorum(&[0, 3, 2]), 3);
    assert_eq!(maximum_quorum(&[2, 1, 4, 3]), 4);
    assert_eq!(maximum_quorum(&[5, 5]), 5);
}
