//! Multipart uploads on a set of real drives: the parts, the completion and the listings, with drives that vanish.
use crate::drive_set::DriveSet;
use crate::support::reader_of;
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_pools::{
    ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart2,
    ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5,
    ErasureObjectsErasureMultipart6, ErasureObjectsErasureMultipart8,
};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ListUploadsArgs, ObjectLayer, PartRef, PartsPage, UploadRef};
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::BucketMetadataStore;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{
    CompletePart, InvalidPart, InvalidUploadID, MalformedUploadID, ObjectInfo, PartInfo,
    PartTooSmall,
};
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

const BUCKET: &str = "bkt";
const MIB: usize = 1 << 20;

fn pattern(length: usize, seed: u8) -> Vec<u8> {
    (0..length).map(|index| (index % 251) as u8 ^ seed).collect()
}

async fn open_upload(set: &DriveSet, object: &str) -> String {
    set.set.new_multipart_upload(BUCKET, object, ObjectOptions::default()).await.expect("new upload").upload_id
}

async fn upload_part(set: &DriveSet, object: &str, upload_id: &str, number: i32, data: &[u8]) -> Result<PartInfo> {
    let part = PartRef { upload: UploadRef::new(BUCKET, object, upload_id), part_id: number };
    set.set.put_object_part(part, &mut reader_of(data), ObjectOptions::default()).await
}

fn named(part: &PartInfo) -> CompletePart {
    CompletePart { part_number: part.part_number, e_tag: part.e_tag.clone(), ..Default::default() }
}

async fn complete(set: &DriveSet, object: &str, upload_id: &str, parts: &[CompletePart]) -> Result<ObjectInfo> {
    set.set.complete_multipart_upload(UploadRef::new(BUCKET, object, upload_id), parts, ObjectOptions::default()).await
}

fn base64_of(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_of_two_parts_completes_and_the_object_reads_back() {
    let set = DriveSet::start("mp-flow").await;
    let upload_id = open_upload(&set, "big/object").await;
    let first = pattern(5 * MIB + 17, 1);
    let second = pattern(1000, 2);
    let part_one = upload_part(&set, "big/object", &upload_id, 1, &first).await.expect("part 1");
    let part_two = upload_part(&set, "big/object", &upload_id, 2, &second).await.expect("part 2");
    assert_eq!(part_one.size, first.len() as i64);

    let info = complete(&set, "big/object", &upload_id, &[named(&part_one), named(&part_two)]).await.expect("complete");
    assert_eq!(info.size, (first.len() + second.len()) as i64);
    assert!(info.e_tag.ends_with("-2"), "{}", info.e_tag);
    let mut expected = first;
    expected.extend_from_slice(&second);
    assert_eq!(set.read(BUCKET, "big/object").await.unwrap(), expected);
    let gone = set.set.get_multipart_info(BUCKET, "big/object", &upload_id, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&gone).is_some(), "{gone}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_parts_of_an_upload_are_listed_in_pages() {
    let set = DriveSet::start("mp-parts").await;
    let upload_id = open_upload(&set, "obj").await;
    for number in 1..=3 {
        upload_part(&set, "obj", &upload_id, number, &pattern(100 * number as usize, number as u8)).await.expect("part");
    }
    let upload = UploadRef::new(BUCKET, "obj", &upload_id);
    let list = |marker: i32, max_parts: i32| set.set.list_object_parts(upload, PartsPage { part_number_marker: marker, max_parts }, ObjectOptions::default());

    let first_page = list(0, 2).await.unwrap();
    assert_eq!(first_page.parts.iter().map(|part| part.part_number).collect::<Vec<_>>(), vec![1, 2]);
    assert!(first_page.is_truncated);
    assert_eq!(first_page.next_part_number_marker, 2);
    let rest = list(2, 10).await.unwrap();
    assert_eq!(rest.parts.iter().map(|part| (part.part_number, part.size)).collect::<Vec<_>>(), vec![(3, 300)]);
    assert!(!rest.is_truncated);
    assert!(list(3, 10).await.unwrap().parts.is_empty(), "nothing follows the last part");
    assert!(list(42, 10).await.unwrap().parts.is_empty(), "a marker that is not a part leaves nothing to list");
    let none_asked = list(0, 0).await.unwrap();
    assert!(none_asked.parts.is_empty() && none_asked.max_parts == 0);
    let unknown = set.set.list_object_parts(UploadRef::new(BUCKET, "obj", "not-an-upload"), PartsPage { part_number_marker: 0, max_parts: 1 }, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&unknown).is_some(), "{unknown}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_that_names_a_wrong_part_is_refused() {
    let set = DriveSet::start("mp-refuse").await;
    let upload_id = open_upload(&set, "obj").await;
    let small = upload_part(&set, "obj", &upload_id, 1, &pattern(100, 1)).await.unwrap();
    let last = upload_part(&set, "obj", &upload_id, 2, &pattern(100, 2)).await.unwrap();

    let too_small = complete(&set, "obj", &upload_id, &[named(&small), named(&last)]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PartTooSmall>(&too_small).is_some(), "{too_small}");
    let missing = complete(&set, "obj", &upload_id, &[CompletePart { part_number: 9, e_tag: "abc".into(), ..Default::default() }]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidPart>(&missing).is_some(), "{missing}");
    let wrong_tag = complete(&set, "obj", &upload_id, &[CompletePart { part_number: 2, e_tag: "0000".into(), ..Default::default() }]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidPart>(&wrong_tag).is_some(), "{wrong_tag}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_aborted_upload_is_gone_and_a_malformed_id_is_refused() {
    let set = DriveSet::start("mp-abort").await;
    let upload_id = open_upload(&set, "obj").await;
    upload_part(&set, "obj", &upload_id, 1, &pattern(100, 1)).await.unwrap();
    set.set.abort_multipart_upload(BUCKET, "obj", &upload_id, ObjectOptions::default()).await.expect("abort");
    let again = set.set.abort_multipart_upload(BUCKET, "obj", &upload_id, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&again).is_some(), "{again}");
    let malformed = set.set.abort_multipart_upload(BUCKET, "obj", "***", ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, MalformedUploadID>(&malformed).is_some(), "{malformed}");
    // a well-formed ID that names a directory outside the upload is refused before it reaches a drive
    let escaping = base64_of("deployment-1../x");
    let refused = set.set.abort_multipart_upload(BUCKET, "obj", &escaping, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&refused).is_some(), "{refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_is_written_while_one_drive_is_offline_and_refused_when_two_are() {
    let set = DriveSet::start("mp-quorum").await;
    let upload_id = open_upload(&set, "obj").await;
    set.drives[0].go_offline();
    upload_part(&set, "obj", &upload_id, 1, &pattern(2000, 1)).await.expect("one drive down is within the quorum");
    set.drives[1].go_offline();
    let error = upload_part(&set, "obj", &upload_id, 2, &pattern(2000, 2)).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploads_are_listed_from_the_drives_with_prefix_and_pages() {
    let set = DriveSet::start("mp-list").await;
    let first = open_upload(&set, "dir/one").await;
    let _second = open_upload(&set, "dir/two").await;
    let args = |prefix: &'static str, max_uploads| ListUploadsArgs { bucket: BUCKET, prefix, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads };
    let exact = set.set.list_multipart_uploads(args("dir/one", 10)).await.unwrap();
    assert_eq!(exact.uploads.iter().map(|upload| upload.upload_id.clone()).collect::<Vec<_>>(), vec![first]);
    let nothing = set.set.list_multipart_uploads(args("dir/zzz", 10)).await.unwrap();
    assert!(nothing.uploads.is_empty());
}

fn days_ago(days: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp(chrono::Utc::now() - chrono::Duration::days(days))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploads_older_than_the_expiry_are_removed_and_younger_ones_are_kept() {
    let set = DriveSet::start("mp-stale").await;
    let stale = set.set.new_multipart_upload(BUCKET, "stale/object", ObjectOptions { m_time: days_ago(3), ..Default::default() }).await.expect("old upload").upload_id;
    upload_part(&set, "stale/object", &stale, 1, &pattern(100, 1)).await.expect("part of the old upload");
    let fresh = open_upload(&set, "fresh/object").await;
    // a leftover directory of the temporary area that nobody touched for days is trashed, a trash directory is left to its own routine
    for drive in 0..4 {
        let old_directory = set.system_directory(drive).join("tmp").join("leftover");
        std::fs::create_dir_all(&old_directory).unwrap();
        std::fs::File::open(&old_directory).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 3600)).unwrap();
        std::fs::create_dir_all(set.system_directory(drive).join("tmp").join(".trash")).unwrap();
        std::fs::create_dir_all(set.system_directory(drive).join("tmp").join("recent")).unwrap();
    }

    set.set.cleanup_stale_uploads().await;

    let gone = set.set.get_multipart_info(BUCKET, "stale/object", &stale, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&gone).is_some(), "{gone}");
    set.set.get_multipart_info(BUCKET, "fresh/object", &fresh, ObjectOptions::default()).await.expect("the fresh upload stays");
    assert!(!set.system_directory(0).join("tmp").join("leftover").exists());
    assert!(set.system_directory(0).join("tmp").join("recent").exists());
}
