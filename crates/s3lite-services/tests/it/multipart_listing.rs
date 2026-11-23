//! Listings of multipart uploads: the pagination rules of a merged listing, and the listing of the uploads of a key from the
//! drives of a set, with drives that cannot answer.
use crate::drive_set::DriveSet;
use s3lite_config::internal::config::drive;
use s3lite_pools::{ErasureObjectsErasureMultipart4, UploadsPagination};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ListUploadsArgs, ObjectLayer};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::BucketMetadataStore;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{ListMultipartsInfo, MultipartInfo};
use s3lite_types::cmd::storage_errors::StorageError;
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

fn base64_of(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text)
}

async fn open_upload(set: &DriveSet, object: &str) -> String {
    set.set.new_multipart_upload(BUCKET, object, ObjectOptions::default()).await.expect("new upload").upload_id
}

fn upload_id_at(uuid_digit: char, nanos: i64) -> String {
    let uuid = uuid_digit.to_string().repeat(8) + "-1111-4111-8111-" + &uuid_digit.to_string().repeat(12);
    base64_of(&format!("deployment-1.{uuid}x{nanos}"))
}

fn listed(object: &str, upload_id: &str, nanos: i64) -> MultipartInfo {
    MultipartInfo { bucket: BUCKET.to_string(), object: object.to_string(), upload_id: upload_id.to_string(), initiated: s3lite_time::Timestamp(chrono::DateTime::from_timestamp_nanos(nanos)), ..Default::default() }
}

fn names(result: &ListMultipartsInfo) -> Vec<String> {
    result.uploads.iter().map(|upload| format!("{}#{}", upload.object, upload.initiated.timestamp_nanos_opt().unwrap())).chain(result.common_prefixes.iter().map(|prefix| format!("{prefix} (prefix)"))).collect()
}

type Pager = dyn Fn(&str, &str, &str, &str, i32) -> ListMultipartsInfo;

/// The pagination of a fixed set of uploads: (prefix, key marker, upload ID marker, delimiter, max uploads).
fn pager(uploads: Vec<MultipartInfo>) -> Box<Pager> {
    Box::new(move |prefix, key_marker, upload_id_marker, delimiter, max_uploads| UploadsPagination { prefix, key_marker, upload_id_marker, delimiter, max_uploads }.paginate(uploads.clone()))
}

fn assert_pages_are_cut_by_size(page: &Pager, second: &str) {
    assert!(page("", "", "", "", 0).uploads.is_empty(), "no room for any upload");
    let everything = page("", "", "", "", 100);
    assert_eq!(names(&everything), ["dir/a#1000", "dir/a#2000", "dir/b#2000", "top#1000"], "sorted, without the duplicate");
    assert!(!everything.is_truncated);

    let first_page = page("", "", "", "", 2);
    assert!(first_page.is_truncated);
    assert_eq!((first_page.next_key_marker.as_str(), first_page.next_upload_id_marker.as_str()), ("dir/a", second));
    let rest = page("", &first_page.next_key_marker, &first_page.next_upload_id_marker, "", 100);
    assert_eq!(names(&rest), ["dir/b#2000", "top#1000"]);
}

fn assert_markers_skip_what_was_listed(page: &Pager, first: &str) {
    assert_eq!(names(&page("", "dir/a", "", "", 100)), ["dir/b#2000", "top#1000"], "a key marker without an upload ID skips the whole key");
    assert_eq!(names(&page("", "dir/a", first, "", 100)), ["dir/a#2000", "dir/b#2000", "top#1000"]);
    assert_eq!(names(&page("", "dir/a", &upload_id_at('c', 1_500), "", 100)), ["dir/a#2000", "dir/b#2000", "top#1000"], "an upload that began before the marker was passed");
    assert_eq!(names(&page("", "dir/a", &upload_id_at('d', 3_000), "", 100)), ["dir/b#2000", "top#1000"]);
    assert_eq!(names(&page("", "dir/a", "not-an-upload-id", "", 100)).first().map(String::as_str), Some("dir/a#1000"), "an unreadable marker orders nothing before it");
}

fn assert_delimiter_groups_prefixes(page: &Pager) {
    let grouped = page("", "", "", "/", 100);
    assert_eq!(names(&grouped), ["top#1000", "dir/ (prefix)"]);
    let below = page("dir/", "", "", "/", 100);
    assert_eq!(names(&below), ["dir/a#1000", "dir/a#2000", "dir/b#2000"], "no delimiter after the prefix");
    let cut_inside = page("", "", "", "/", 1);
    assert!(cut_inside.is_truncated);
    assert_eq!(cut_inside.next_key_marker, "dir/", "a page that ends with a common prefix continues after it");
    assert_eq!(names(&page("", "dir/", "", "/", 100)), ["top#1000"], "the prefix that was listed is not listed again");
    assert_eq!(names(&page("dir", "", "", "", 100)), ["dir/a#1000", "dir/a#2000", "dir/b#2000"]);
}

#[test]
fn a_merged_listing_of_uploads_is_cut_into_pages_by_the_s3_rules() {
    let first = upload_id_at('a', 1_000);
    let second = upload_id_at('b', 2_000);
    let uploads = vec![listed("dir/b", &second, 2_000), listed("dir/a", &first, 1_000), listed("dir/a", &first, 1_000), listed("dir/a", &second, 2_000), listed("top", &first, 1_000)];
    let page = pager(uploads);

    assert_pages_are_cut_by_size(&page, &second);
    assert_markers_skip_what_was_listed(&page, &first);
    assert_delimiter_groups_prefixes(&page);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_uploads_of_one_key_are_listed_oldest_first_in_pages_after_a_marker() {
    let set = DriveSet::start("mpl-pages").await;
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(open_upload(&set, "key").await);
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    let args = |upload_id_marker: &'static str, max_uploads| ListUploadsArgs { bucket: BUCKET, prefix: "key", key_marker: "", upload_id_marker, delimiter: "", max_uploads };
    let all = set.set.list_multipart_uploads(args("", 10)).await.unwrap();
    assert_eq!(all.uploads.iter().map(|upload| upload.upload_id.clone()).collect::<Vec<_>>(), ids, "oldest first");
    assert!(!all.is_truncated && all.next_upload_id_marker.is_empty());
    let page = set.set.list_multipart_uploads(args("", 2)).await.unwrap();
    assert!(page.is_truncated);
    assert_eq!(page.next_upload_id_marker, ids[1]);
    let marker: &'static str = Box::leak(ids[1].clone().into_boxed_str());
    let rest = set.set.list_multipart_uploads(args(marker, 10)).await.unwrap();
    assert_eq!(rest.uploads.iter().map(|upload| upload.upload_id.clone()).collect::<Vec<_>>(), vec![ids[2].clone()]);
    let unknown = set.set.list_multipart_uploads(args("not-in-the-list", 10)).await.unwrap();
    assert!(unknown.uploads.is_empty(), "a marker that is no upload of the key lists nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listing_uploads_survives_a_drive_that_cannot_list_and_reports_a_failure_of_all() {
    let set = DriveSet::start("mpl-faults").await;
    open_upload(&set, "key").await;
    let args = ListUploadsArgs { bucket: BUCKET, prefix: "key", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 };
    for drive in &set.drives[..3] {
        drive.fail("list_dir", || StorageError::DiskNotFound);
    }
    let found = set.set.list_multipart_uploads(args).await.unwrap();
    assert_eq!(found.uploads.len(), 1, "the one drive that answers lists the upload");
    for drive in &set.drives {
        drive.clear();
        drive.fail("list_dir", || StorageError::FaultyDisk);
    }
    assert!(set.set.list_multipart_uploads(args).await.is_err());
    for drive in &set.drives {
        drive.clear();
        drive.fail("list_dir", || StorageError::FileNotFound);
    }
    assert!(set.set.list_multipart_uploads(args).await.unwrap().uploads.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploads_are_listed_from_remote_or_healing_drives_when_no_local_drive_is_usable() {
    let set = DriveSet::start("mpl-remote").await;
    open_upload(&set, "key").await;
    let args = ListUploadsArgs { bucket: BUCKET, prefix: "key", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 };
    for drive in &set.drives {
        drive.pretend_remote();
    }
    assert_eq!(set.set.list_multipart_uploads(args).await.unwrap().uploads.len(), 1, "no local drive: any online drive lists");
    set.drives[0].tweak_info(|info| info.healing = true);
    assert_eq!(set.set.list_multipart_uploads(args).await.unwrap().uploads.len(), 1, "a healing drive is left out when there is one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_directory_without_a_time_in_its_name_takes_the_time_of_its_metadata() {
    let set = DriveSet::start("mpl-legacy-id").await;
    open_upload(&set, "key").await;
    for drive in 0..4 {
        let multipart = set.system_directory(drive).join("multipart");
        let sha_dir = std::fs::read_dir(&multipart).unwrap().flatten().next().expect("the upload of the key").path();
        let upload_dir = std::fs::read_dir(&sha_dir).unwrap().flatten().next().unwrap().path();
        let plain = upload_dir.with_file_name(upload_dir.file_name().unwrap().to_string_lossy().split('x').next().unwrap().to_string());
        std::fs::rename(&upload_dir, &plain).unwrap();
    }
    let args = ListUploadsArgs { bucket: BUCKET, prefix: "key", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 };
    let found = set.set.list_multipart_uploads(args).await.unwrap();
    assert_eq!(found.uploads.len(), 1);
    assert!(!found.uploads[0].initiated.is_zero());
    for drive in &set.drives {
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    assert!(set.set.list_multipart_uploads(args).await.is_err());
}
