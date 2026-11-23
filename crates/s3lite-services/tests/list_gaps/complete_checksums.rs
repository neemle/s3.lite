//! The completion of an upload that was opened with a checksum: the checksum of every part, the checksum of the whole
//! object (a composite one, or one of the full object), and what a request that asks for another checksum is told.
use crate::drive_set::DriveSet;
use crate::parts::{BUCKET, MIB, checksum_of, complete, named, open_upload, pattern, put_part, rewrite_uploads};
use crate::prelude::Error;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, done};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{CompletePart, InvalidPart, MultipartChecksumError, PartInfo};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::hash;

/// The options of the opening of an upload for the checksum: a request marks the algorithm as one of a multipart upload.
fn with_checksum(kind: hash::ChecksumType) -> ObjectOptions {
    let kind = kind | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
    ObjectOptions { want_checksum: Some(hash::Checksum { type_: kind, ..Default::default() }), ..Default::default() }
}

fn invalid_part(error: &Error) -> &InvalidPart {
    s3lite_errkit::find::<_, InvalidPart>(error).unwrap_or_else(|| panic!("an invalid part was expected: {error}"))
}

/// An upload of two parts with a composite CRC32 checksum, every part put with its checksum.
struct Composite {
    set: DriveSet,
    upload_id: String,
    first: Vec<u8>,
    second: Vec<u8>,
    first_crc: hash::Checksum,
    second_crc: hash::Checksum,
    part_one: PartInfo,
    part_two: PartInfo,
    /// The checksum of the checksums of the two parts.
    composite: hash::Checksum,
}

impl Composite {
    async fn start(tag: &str) -> Composite {
        let set = DriveSet::start(tag).await;
        let (first, second) = (pattern(5 * MIB + 3, 1), pattern(900, 2));
        let (first_crc, second_crc) = (checksum_of(hash::CHECKSUM_CRC32, &first), checksum_of(hash::CHECKSUM_CRC32, &second));
        let upload_id = open_upload(&set, "obj", with_checksum(hash::CHECKSUM_CRC32)).await;
        let part_one = put_part(&set, ("obj", &upload_id), 1, &first, Some(&first_crc)).await;
        let part_two = put_part(&set, ("obj", &upload_id), 2, &second, Some(&second_crc)).await;
        let composite = checksum_of(hash::CHECKSUM_CRC32, &[first_crc.raw.clone(), second_crc.raw.clone()].concat());
        Composite { set, upload_id, first, second, first_crc, second_crc, part_one, part_two, composite }
    }

    /// A part as the client names it, with a checksum.
    fn with(part: &PartInfo, crc: &hash::Checksum) -> CompletePart {
        CompletePart { checksum_crc32: crc.encoded.clone(), ..named(part) }
    }

    /// The two parts named with their own checksums.
    fn parts(&self) -> [CompletePart; 2] {
        [Self::with(&self.part_one, &self.first_crc), Self::with(&self.part_two, &self.second_crc)]
    }

    /// The options of a completion that wants the object to have `value` for a number of parts.
    fn wanting(value: &hash::Checksum, parts: i64) -> ObjectOptions {
        ObjectOptions { want_checksum: Some(hash::Checksum { want_parts: parts, ..value.clone() }), ..Default::default() }
    }

    async fn refused(&self, parts: &[CompletePart], options: ObjectOptions) -> Error {
        complete(&self.set, "obj", &self.upload_id, parts, options).await.unwrap_err()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_composite_completion_has_to_name_the_checksum_of_every_part_and_each_one_has_to_fit() {
    let upload = Composite::start("lg-crc-parts").await;
    let unnamed = [named(&upload.part_one), named(&upload.part_two)];
    let missing = upload.refused(&unnamed, ObjectOptions::default()).await;
    assert!(s3lite_errkit::has(&missing, &MultipartChecksumError::MissingPartChecksum), "a composite completion has to name the checksum of every part: {missing}");

    let swapped = [Composite::with(&upload.part_one, &upload.second_crc), Composite::with(&upload.part_two, &upload.second_crc)];
    let wrong = upload.refused(&swapped, ObjectOptions::default()).await;
    let refused = invalid_part(&wrong);
    assert_eq!((refused.part_number, refused.exp_e_tag.as_str(), refused.got_e_tag.as_str()), (1, upload.first_crc.encoded.as_str(), upload.second_crc.encoded.as_str()));

    let under_another_name = [CompletePart { checksum_sha256: upload.first_crc.encoded.clone(), ..named(&upload.part_one) }, Composite::with(&upload.part_two, &upload.second_crc)];
    let misnamed = upload.refused(&under_another_name, ObjectOptions::default()).await;
    let refused = invalid_part(&misnamed);
    assert_eq!((refused.part_number, refused.got_e_tag.as_str()), (1, ""), "a checksum under the wrong algorithm is still checked, and it is not the checksum of the part");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_composite_completion_that_asks_for_another_checksum_is_refused() {
    let upload = Composite::start("lg-crc-asks").await;
    let parts = upload.parts();
    let other_algorithm = upload.refused(&parts, with_checksum(hash::CHECKSUM_SHA256)).await;
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&other_algorithm).is_some(), "the object checksum of another algorithm: {other_algorithm}");
    let other_type = upload.refused(&parts, ObjectOptions { want_checksum_type: "FULL_OBJECT".to_string(), ..Default::default() }).await;
    assert!(s3lite_errkit::has(&other_type, &MultipartChecksumError::CompleteMultipartChecksumTypeMismatch), "{other_type}");
    let wrong_value = upload.refused(&parts, Composite::wanting(&upload.first_crc, 2)).await;
    assert!(s3lite_errkit::has(&wrong_value, &MultipartChecksumError::CompleteMultipartChecksumMismatch), "{wrong_value}");
    let wrong_count = upload.refused(&parts, Composite::wanting(&upload.composite, 3)).await;
    assert!(s3lite_errkit::has(&wrong_count, &MultipartChecksumError::CompleteMultipartChecksumMismatch), "a composite of the right value for another number of parts: {wrong_count}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_completion_that_names_the_composite_keeps_the_checksum_of_the_checksums_of_the_parts() {
    let upload = Composite::start("lg-crc-keeps").await;
    let options = ObjectOptions { want_checksum_type: "COMPOSITE".to_string(), ..Composite::wanting(&upload.composite, 2) };
    let done = complete(&upload.set, "obj", &upload.upload_id, &upload.parts(), options).await.expect("the completion that names the composite");
    let kept = hash::checksum_from_bytes(&done.checksum).expect("the checksum the object keeps");
    assert_eq!(kept.encoded, upload.composite.encoded, "the object keeps the checksum of the checksums of its parts");
    assert!(kept.type_.is(hash::CHECKSUM_CRC32) && kept.type_.is(hash::CHECKSUM_MULTIPART));
    assert_eq!(done.size, (upload.first.len() + upload.second.len()) as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_object_checksum_upload_may_leave_out_the_part_checksums_and_checks_the_whole_object() {
    let set = DriveSet::start("lg-crc-full").await;
    let (first, second) = (pattern(5 * MIB + 11, 3), pattern(1234, 4));
    let (first_crc, second_crc) = (checksum_of(hash::CHECKSUM_CRC64_NVME, &first), checksum_of(hash::CHECKSUM_CRC64_NVME, &second));
    let whole = checksum_of(hash::CHECKSUM_CRC64_NVME, &[first.clone(), second.clone()].concat());
    let upload_id = open_upload(&set, "obj", with_checksum(hash::CHECKSUM_CRC64_NVME)).await;
    let part_one = put_part(&set, ("obj", &upload_id), 1, &first, Some(&first_crc)).await;
    let part_two = put_part(&set, ("obj", &upload_id), 2, &second, Some(&second_crc)).await;
    let unnamed = [named(&part_one), named(&part_two)];
    let wanting = |value: &hash::Checksum| ObjectOptions { want_checksum: Some(value.clone()), want_checksum_type: "FULL_OBJECT".to_string(), ..Default::default() };

    let wrong_part = [CompletePart { checksum_crc64_nvme: second_crc.encoded.clone(), ..named(&part_one) }, named(&part_two)];
    let refused = complete(&set, "obj", &upload_id, &wrong_part, ObjectOptions::default()).await.unwrap_err();
    assert_eq!(invalid_part(&refused).part_number, 1, "a checksum that is sent is checked even when the completion could do without");
    let wrong_whole = complete(&set, "obj", &upload_id, &unnamed, wanting(&first_crc)).await.unwrap_err();
    assert!(s3lite_errkit::has(&wrong_whole, &MultipartChecksumError::CompleteMultipartChecksumMismatch), "{wrong_whole}");
    let composite_asked = complete(&set, "obj", &upload_id, &unnamed, ObjectOptions { want_checksum_type: "COMPOSITE".to_string(), ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::has(&composite_asked, &MultipartChecksumError::CompleteMultipartChecksumTypeMismatch), "{composite_asked}");

    let done = complete(&set, "obj", &upload_id, &unnamed, wanting(&whole)).await.expect("the parts need no checksum of their own");
    let kept = hash::checksum_from_bytes(&done.checksum).expect("the checksum the object keeps");
    assert_eq!(kept.encoded, whole.encoded, "the checksum of the whole object, merged from the checksums of the parts");
    assert_eq!(set.read(BUCKET, "obj").await.unwrap(), [first, second].concat());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_object_checksum_upload_completes_with_the_checksums_of_its_parts_in_the_request() {
    let set = DriveSet::start("lg-crc-full-named").await;
    let data = pattern(700, 5);
    let crc = checksum_of(hash::CHECKSUM_CRC64_NVME, &data);
    let upload_id = open_upload(&set, "obj", with_checksum(hash::CHECKSUM_CRC64_NVME)).await;
    let part = put_part(&set, ("obj", &upload_id), 1, &data, Some(&crc)).await;
    let named_with_checksum = [CompletePart { checksum_crc64_nvme: crc.encoded.clone(), ..named(&part) }];
    let done = complete(&set, "obj", &upload_id, &named_with_checksum, ObjectOptions::default()).await.expect("complete");
    assert_eq!(hash::checksum_from_bytes(&done.checksum).expect("checksum").encoded, crc.encoded, "the checksum of the one part is the checksum of the object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_stored_without_its_checksum_cannot_be_named_in_a_completion_of_a_checksum_upload() {
    let set = DriveSet::start("lg-crc-stored-empty").await;
    let upload_id = open_upload(&set, "obj", ObjectOptions::default()).await;
    let part = put_part(&set, ("obj", &upload_id), 1, &pattern(300, 6), None).await;
    // the upload turns out to have been opened for a checksum, but its part carries none
    rewrite_uploads(&set, &[0, 1, 2, 3], |_, file_info| {
        file_info.metadata.insert(hash::SRV_MULTIPART_CHECKSUM.to_string(), "CRC32".to_string());
    })
    .await;
    let refused = complete(&set, "obj", &upload_id, &[named(&part)], ObjectOptions::default()).await.unwrap_err();
    assert_eq!(invalid_part(&refused).part_number, 1, "{refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_without_checksum_ignores_a_checksum_of_the_parts_and_keeps_none() {
    let set = DriveSet::start("lg-crc-none").await;
    let data = pattern(300, 7);
    let upload_id = open_upload(&set, "obj", ObjectOptions::default()).await;
    let part = put_part(&set, ("obj", &upload_id), 1, &data, None).await;
    let done = complete(&set, "obj", &upload_id, &[CompletePart { checksum_crc32: "AAAAAA==".to_string(), ..named(&part) }], ObjectOptions::default()).await.expect("complete");
    assert!(done.checksum.is_empty(), "no checksum was asked for when the upload was opened");
}
