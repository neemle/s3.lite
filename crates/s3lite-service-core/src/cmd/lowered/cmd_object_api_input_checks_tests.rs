//! The checks every object call runs before it reaches the object layer: the shape of a bucket name, of an object name
//! or prefix, and of the upload id a listing marker or a multipart part call carries.

use super::cmd_object_api_input_checks::*;
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::{BucketNameInvalid, InvalidArgument, InvalidUploadIDKeyCombination, MalformedUploadID, ObjectNameInvalid, ObjectNamePrefixAsSlash, ObjectNameTooLong};

/// The system directories of a node started with the default system directory.
fn sys() -> SysDirs {
    SysDirs::standard()
}

/// The volume of the node itself: a bucket name the checks accept whatever the bucket rules say.
const SYS_BUCKET: &str = ".s3lite.sys";

/// A native multipart upload id: the marker text "<anything>.<uuid>x<nanos>" carried url-safe base64 without padding.
fn native_upload_id() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("c1b2d3e4-5f60-7182-93a4-b5c6d7e8f90a.d5f4c3b2-1a2b-3c4d-5e6f-7a8b9c0d1e2fx1700000000000000000")
}

/// Asserts that the call refused with the answer `T` and gives back the text of that answer.
fn refused<T: std::error::Error + Send + Sync + 'static>(result: anyhow::Result<()>, what: &str) -> String {
    let error = result.expect_err(what);
    assert!(error.downcast_ref::<T>().is_some(), "{what}, but the answer was {error}");
    error.to_string()
}

#[test]
fn a_bucket_is_valid_when_it_follows_the_rules_or_when_it_is_the_volume_of_the_node() {
    check_bucket_name(&sys(), "photos").expect("a plain bucket name is accepted");
    check_bucket_name(&sys(), SYS_BUCKET).expect("the system directory is always a valid bucket");
    check_bucket_name(&sys(), &format!("{SYS_BUCKET}/buckets")).expect("a volume below the system directory is the system directory");
    refused::<BucketNameInvalid>(check_bucket_name(&sys(), "B"), "a bucket of one letter is refused");
    refused::<BucketNameInvalid>(check_bucket_name(&sys(), ""), "no name at all is refused");
}

#[test]
fn the_copy_the_get_and_the_delete_of_an_object_answer_the_same_way_about_their_names() {
    for check in [check_copy_obj_args, check_get_obj_args, check_del_obj_args] {
        check(&Ctx::background(), &sys(), "photos", "2024/a.txt").expect("a plain bucket and object are accepted");
        refused::<BucketNameInvalid>(check(&Ctx::background(), &sys(), "B", "a.txt"), "the bucket of a read call is checked first");
        refused::<ObjectNameInvalid>(check(&Ctx::background(), &sys(), "photos", ""), "a read call needs an object");
    }
}

#[test]
fn an_object_of_a_read_call_must_not_traverse_a_path_or_hold_a_double_separator() {
    for object in ["a//b", "../secret", "a/./b", "a\0b"] {
        refused::<ObjectNameInvalid>(check_get_obj_args(&Ctx::background(), &sys(), "photos", object), "{object} is not a name the node will read");
    }
}

#[test]
fn a_listing_takes_an_empty_prefix_and_refuses_a_prefix_that_is_not_a_path() {
    check_list_bucket_and_prefix(&sys(), "photos", "").expect("a listing of a whole bucket has no prefix");
    check_list_bucket_and_prefix(&sys(), SYS_BUCKET, "a/b").expect("the system volume can be listed");
    refused::<BucketNameInvalid>(check_list_bucket_and_prefix(&sys(), "B", ""), "the bucket of a listing is checked first");
    refused::<ObjectNameInvalid>(check_list_bucket_and_prefix(&sys(), "photos", "a//b"), "a listing prefix is a path");

    check_list_objs_args(&Ctx::background(), &sys(), "photos", "2024/", "marker").expect("a listing with a marker and a good prefix is accepted");
    refused::<ObjectNameInvalid>(check_list_objs_args(&Ctx::background(), &sys(), "photos", "..", "marker"), "a listing may not walk out of the bucket");
}

#[test]
fn the_upload_id_marker_of_a_listing_is_only_checked_when_a_key_marker_came_with_it() {
    refused::<BucketNameInvalid>(check_list_multipart_args(&sys(), "B", "", "", ""), "a multipart listing checks the bucket even with no markers");
    check_list_multipart_args(&sys(), "photos", "", "photos/", "").expect("without an upload id there is nothing to check");
    check_list_multipart_args(&sys(), "photos", "", "", "not-an-upload-id").expect("S3 ignores an upload id marker that has no key marker");

    refused::<InvalidUploadIDKeyCombination>(check_list_multipart_args(&sys(), "photos", "", "photos/", &native_upload_id()), "a key marker ending in a slash names a directory, not an upload");
    refused::<MalformedUploadID>(check_list_multipart_args(&sys(), "photos", "", "photos", "not base64!!"), "the upload id marker must be base64");
    refused::<InvalidArgument>(check_list_multipart_args(&sys(), "photos", "", "photos", &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("plain-text")), "a base64 id that is not a native upload id is refused");
    check_list_multipart_args(&sys(), "photos", "2024/", "photos/a", &native_upload_id()).expect("a native upload id with a plain key marker continues the listing");
}

#[test]
fn every_multipart_call_refuses_an_upload_id_that_is_not_base64() {
    for check in [check_put_object_part_args, check_list_parts_args, check_complete_multipart_args, check_abort_multipart_args] {
        refused::<MalformedUploadID>(check(&Ctx::background(), &sys(), "photos", "a.txt", "not base64!!"), "the upload id of a multipart call must be base64");
        check(&Ctx::background(), &sys(), "photos", "a.txt", &native_upload_id()).expect("a native upload id is accepted");
    }
    check_multipart_object_args(&Ctx::background(), &sys(), SYS_BUCKET, "a.txt", &native_upload_id()).expect("a multipart call on the system volume is accepted");
    refused::<BucketNameInvalid>(check_multipart_object_args(&Ctx::background(), &sys(), "B", "a.txt", &native_upload_id()), "the bucket of a multipart call is checked after the upload id");
    refused::<ObjectNameInvalid>(check_multipart_object_args(&Ctx::background(), &sys(), "photos", "trailing/", &native_upload_id()), "a multipart part belongs to an object, not to a directory");

    check_new_multipart_args(&Ctx::background(), &sys(), "photos", "a.txt").expect("starting an upload of a good object is accepted");
    refused::<ObjectNameTooLong>(check_new_multipart_args(&Ctx::background(), &sys(), "photos", &"x".repeat(1025)), "an object longer than 1024 bytes cannot hold an upload");
}

#[test]
fn an_object_name_is_checked_for_its_length_its_leading_slash_and_its_trailing_slash() {
    check_object_args(&Ctx::background(), &sys(), "photos", "2024/a.txt").expect("a plain object name is accepted");
    refused::<ObjectNameTooLong>(check_object_args(&Ctx::background(), &sys(), "photos", &"x".repeat(1025)), "1024 bytes is the longest name");
    refused::<ObjectNamePrefixAsSlash>(check_object_args(&Ctx::background(), &sys(), "photos", "/a.txt"), "a name cannot start with a slash");
    refused::<ObjectNameInvalid>(check_object_args(&Ctx::background(), &sys(), "photos", "a.txt/"), "a name cannot end with a slash");
    refused::<ObjectNameInvalid>(check_object_args(&Ctx::background(), &sys(), "photos", ""), "a multipart call needs an object");
    refused::<BucketNameInvalid>(check_object_args(&Ctx::background(), &sys(), "B", "a.txt"), "the bucket is checked first");
}

#[test]
fn a_put_object_may_name_a_prefix_but_never_an_empty_or_bad_name() {
    check_put_object_args(&Ctx::background(), &sys(), "photos", "2024/").expect("a put may name a directory prefix");
    refused::<ObjectNameInvalid>(check_put_object_args(&Ctx::background(), &sys(), "photos", ""), "a put needs an object");
    refused::<ObjectNameInvalid>(check_put_object_args(&Ctx::background(), &sys(), "photos", "a//b"), "a put cannot name a doubled separator");
    refused::<ObjectNameTooLong>(check_put_object_args(&Ctx::background(), &sys(), "photos", &"x".repeat(1025)), "the length limit is the same for a put");
    refused::<ObjectNamePrefixAsSlash>(check_put_object_args(&Ctx::background(), &sys(), "photos", "/a.txt"), "the leading slash is refused before the name itself");
    refused::<BucketNameInvalid>(check_put_object_args(&Ctx::background(), &sys(), "B", "a.txt"), "the bucket is checked first");
}

#[test]
fn a_continuation_marker_carries_the_time_its_upload_started() {
    let marker = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
    let id = "object.9f1c6e0e-3b52-4f4e-8c57-0a0f6b0d2b11x1700000000123456789";
    assert_eq!(multipart_marker_time(&marker(id)).map(|time| time.unix_nanos()), Some(1_700_000_000_123_456_789));
    for text in ["no dot here", "object.garbage"] {
        assert!(multipart_marker_time(&marker(text)).is_none(), "{text}");
    }
    assert!(multipart_marker_time("***").is_none());
}
