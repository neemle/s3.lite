//! The argument checks of the object API: which bucket, object, prefix and upload ID shapes each call refuses, and how.
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::{
    check_abort_multipart_args, check_complete_multipart_args, check_copy_obj_args,
    check_del_obj_args, check_get_obj_args, check_list_parts_args, check_multipart_object_args,
    check_put_object_part_args,
};
use s3lite_types::cmd::InvalidArgument;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_types::cmd::InvalidUploadIDKeyCombination;
use s3lite_types::cmd::MalformedUploadID;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_service_core::cmd::check_bucket_and_object_names;
use s3lite_service_core::cmd::check_bucket_name;
use s3lite_service_core::cmd::check_list_multipart_args;
use s3lite_service_core::cmd::check_list_objs_args;
use s3lite_service_core::cmd::check_new_multipart_args;
use s3lite_service_core::cmd::check_put_object_args;
use s3lite_errkit::find;
use s3lite_types::cmd::{BucketNameInvalid, ObjectNameInvalid, ObjectNamePrefixAsSlash, ObjectNameTooLong};

const UPLOAD_UUID: &str = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23";

fn sys_dirs() -> SysDirs {
    SysDirs::new(".s3lite.sys").expect("system directory")
}

fn context() -> Ctx {
    Ctx::background()
}

fn encode(text: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text)
}

/// An upload ID as the native multipart store makes it: base64 of "<deployment>.<uuid>x<creation nanoseconds>".
fn native_upload_id() -> String {
    encode(&format!("deployment.{UPLOAD_UUID}x1700000000123456789"))
}

fn long_name() -> String {
    "a".repeat(1025)
}

#[test]
fn the_meta_bucket_is_a_valid_bucket_and_other_names_follow_the_strict_rules() {
    let sys = sys_dirs();
    assert!(check_bucket_name(&sys, ".s3lite.sys").is_ok());
    assert!(check_bucket_name(&sys, "photos").is_ok());
    for bucket in ["", "ab", "UPPER", "bad_name", "-leading"] {
        let error = check_bucket_name(&sys, bucket).expect_err(bucket);
        assert_eq!(find::<_, BucketNameInvalid>(&error).map(|invalid| invalid.bucket.clone()), Some(bucket.to_string()));
    }
}

#[test]
fn object_names_are_checked_against_the_prefix_rules_and_must_not_be_empty() {
    let sys = sys_dirs();
    assert!(check_bucket_and_object_names(&context(), &sys, "photos", "a/b.jpg").is_ok());
    for object in ["", "a//b", "a/../b", "a\0b"] {
        let error = check_bucket_and_object_names(&context(), &sys, "photos", object).expect_err(object);
        assert!(find::<_, ObjectNameInvalid>(&error).is_some(), "{object:?}: {error:#}");
    }
    let error = check_bucket_and_object_names(&context(), &sys, "x", "a").expect_err("bucket");
    assert!(find::<_, BucketNameInvalid>(&error).is_some());
}

#[test]
fn get_copy_and_delete_check_the_names_the_same_way() {
    let sys = sys_dirs();
    for check in [check_get_obj_args, check_copy_obj_args, check_del_obj_args] {
        assert!(check(&context(), &sys, "photos", "ok").is_ok());
        assert!(find::<_, ObjectNameInvalid>(&check(&context(), &sys, "photos", "").unwrap_err()).is_some());
    }
}

#[test]
fn a_listing_checks_the_bucket_and_the_prefix_but_allows_an_empty_prefix() {
    let sys = sys_dirs();
    assert!(check_list_objs_args(&context(), &sys, "photos", "", "marker").is_ok());
    assert!(check_list_objs_args(&context(), &sys, "photos", "dir/", "").is_ok());
    assert!(find::<_, ObjectNameInvalid>(&check_list_objs_args(&context(), &sys, "photos", "a//b", "").unwrap_err()).is_some());
    assert!(find::<_, BucketNameInvalid>(&check_list_objs_args(&context(), &sys, "Photos", "", "").unwrap_err()).is_some());
}

#[test]
fn the_multipart_listing_ignores_the_upload_marker_without_a_key_marker() {
    let sys = sys_dirs();
    assert!(check_list_multipart_args(&sys, "photos", "", "", "").is_ok());
    assert!(check_list_multipart_args(&sys, "photos", "", "key", "").is_ok());
    assert!(check_list_multipart_args(&sys, "photos", "", "", "not even base64 ***").is_ok());
    assert!(find::<_, ObjectNameInvalid>(&check_list_multipart_args(&sys, "photos", "a//b", "", "").unwrap_err()).is_some());
}

#[test]
fn a_multipart_listing_marker_must_be_a_native_upload_id_of_a_key_that_is_not_a_directory() {
    let sys = sys_dirs();
    assert!(check_list_multipart_args(&sys, "photos", "", "key", &native_upload_id()).is_ok());
    let directory = check_list_multipart_args(&sys, "photos", "", "dir/", &native_upload_id()).unwrap_err();
    assert!(find::<_, InvalidUploadIDKeyCombination>(&directory).is_some());
    let not_base64 = check_list_multipart_args(&sys, "photos", "", "key", "***").unwrap_err();
    assert!(find::<_, MalformedUploadID>(&not_base64).is_some());
    let not_native = check_list_multipart_args(&sys, "photos", "", "key", &encode("no-dot-here")).unwrap_err();
    let invalid = find::<_, InvalidArgument>(&not_native).expect("invalid argument");
    assert_eq!(invalid.object, "key");
}

#[test]
fn every_upload_call_refuses_an_upload_id_that_is_not_base64() {
    let sys = sys_dirs();
    let calls = [check_multipart_object_args, check_put_object_part_args, check_list_parts_args, check_complete_multipart_args, check_abort_multipart_args];
    for call in calls {
        assert!(call(&context(), &sys, "photos", "key", &native_upload_id()).is_ok());
        let error = call(&context(), &sys, "photos", "key", "***").unwrap_err();
        assert_eq!(find::<_, MalformedUploadID>(&error).map(|malformed| malformed.upload_id.clone()), Some("***".to_string()));
        assert!(find::<_, ObjectNameInvalid>(&call(&context(), &sys, "photos", "", &native_upload_id()).unwrap_err()).is_some());
    }
}

#[test]
fn a_new_upload_checks_the_object_like_a_write_of_a_whole_object() {
    let sys = sys_dirs();
    assert!(check_new_multipart_args(&context(), &sys, "photos", "ok").is_ok());
    assert!(find::<_, ObjectNameTooLong>(&check_new_multipart_args(&context(), &sys, "photos", &long_name()).unwrap_err()).is_some());
    assert!(find::<_, ObjectNamePrefixAsSlash>(&check_new_multipart_args(&context(), &sys, "photos", "/lead").unwrap_err()).is_some());
    assert!(find::<_, ObjectNameInvalid>(&check_new_multipart_args(&context(), &sys, "photos", "dir/").unwrap_err()).is_some());
}

#[test]
fn a_put_refuses_what_a_get_would_accept_as_a_prefix_only_in_the_places_s3_does() {
    let sys = sys_dirs();
    assert!(check_put_object_args(&context(), &sys, "photos", "dir/").is_ok());
    for object in ["", "a//b"] {
        assert!(find::<_, ObjectNameInvalid>(&check_put_object_args(&context(), &sys, "photos", object).unwrap_err()).is_some(), "{object:?}");
    }
    assert!(find::<_, ObjectNameTooLong>(&check_put_object_args(&context(), &sys, "photos", &long_name()).unwrap_err()).is_some());
    assert!(find::<_, BucketNameInvalid>(&check_put_object_args(&context(), &sys, "X", "a").unwrap_err()).is_some());
}
