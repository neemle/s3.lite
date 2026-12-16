//! Multipart uploads on a server of four drives: parts written, listed, checked and put together, and what a failing
//! drive does to each step.

use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
use s3lite_ports::ports::object::{ListUploadsArgs, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef};
use s3lite_testkit::drive_faults::{DriveFaults, Op, Rule};
use s3lite_testkit::services_server::{TestServer, reader_of};
use s3lite_types::cmd::{CompletePart, PartInfo};
use tokio::io::AsyncReadExt;

const PART: usize = 5 << 20;

fn options() -> ObjectOptions {
    ObjectOptions::default()
}

/// The server reads its identity providers and plugins from the environment: a test takes none from its caller.
fn without_caller_settings() {
    static CLEARED: std::sync::Once = std::sync::Once::new();
    CLEARED.call_once(|| {
        // the variable prefix of the original server, whose name no Rust source holds
        let original = include_str!("../../../tests/fixtures/vendor_compat.txt").lines().find_map(|line| line.strip_prefix("env_prefix ")).expect("the fixture names the prefix");
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            let stem = text.trim_start_matches('_');
            if ["S3LITE_", "SILO_", original]
                .iter()
                .any(|prefix| stem.starts_with(prefix))
            {
                // SAFETY: every test of this binary comes here before it starts a server, and waits until this is done
                unsafe { std::env::remove_var(&name) };
            }
        }
    });
}

async fn server(tag: &str) -> TestServer {
    without_caller_settings();
    TestServer::start(tag).await
}

async fn faulty_server(tag: &str) -> (TestServer, std::sync::Arc<DriveFaults>) {
    without_caller_settings();
    TestServer::start_faulty(tag).await
}

fn uploads<'a>(upload_id_marker: &'a str, max_uploads: i32) -> ListUploadsArgs<'a> {
    ListUploadsArgs {
        bucket: "bucket",
        prefix: "object",
        key_marker: "object",
        upload_id_marker,
        delimiter: "",
        max_uploads,
    }
}

async fn page_of(objects: &dyn ObjectLayer, args: ListUploadsArgs<'_>) -> (Vec<String>, bool) {
    let found = objects
        .list_multipart_uploads(&Ctx::background(), args)
        .await
        .expect("listed");
    (
        found.uploads.into_iter().map(|upload| upload.upload_id).collect(),
        found.is_truncated,
    )
}

async fn listed(objects: &dyn ObjectLayer, marker: &str, max_uploads: i32) -> (Vec<String>, bool) {
    page_of(objects, uploads(marker, max_uploads)).await
}

/// A page without any marker.
async fn listed_from_the_start(objects: &dyn ObjectLayer, max_uploads: i32) -> (Vec<String>, bool) {
    page_of(
        objects,
        ListUploadsArgs {
            key_marker: "",
            ..uploads("", max_uploads)
        },
    )
    .await
}

async fn started(objects: &dyn ObjectLayer, object: &str) -> String {
    let started = objects
        .new_multipart_upload(&Ctx::background(), "bucket", object, options())
        .await;
    started.expect("an upload").upload_id
}

async fn put_part(
    objects: &dyn ObjectLayer,
    upload: UploadRef<'_>,
    number: i32,
    data: &[u8],
) -> anyhow::Result<PartInfo> {
    let part = PartRef {
        upload,
        part_id: number,
    };
    objects
        .put_object_part(&Ctx::background(), part, reader_of(data), options())
        .await
}

fn completion(parts: &[&PartInfo]) -> Vec<CompletePart> {
    let listed = parts.iter().map(|part| CompletePart {
        part_number: part.part_number,
        e_tag: part.e_tag.clone(),
        ..Default::default()
    });
    listed.collect()
}

async fn refused(objects: &dyn ObjectLayer, upload: UploadRef<'_>, parts: Vec<CompletePart>) -> String {
    let done = objects
        .complete_multipart_upload(&Ctx::background(), upload, parts, options())
        .await;
    done.expect_err("refused").to_string()
}

async fn parts_page(objects: &dyn ObjectLayer, upload: UploadRef<'_>, marker: i32, max_parts: i32) -> (Vec<i32>, bool) {
    let page = PartsPage {
        part_number_marker: marker,
        max_parts,
    };
    let listed = objects
        .list_object_parts(&Ctx::background(), upload, page, options())
        .await
        .expect("listed");
    (
        listed.parts.iter().map(|part| part.part_number).collect(),
        listed.is_truncated,
    )
}

async fn content_of(objects: &dyn ObjectLayer, object: &str) -> Vec<u8> {
    let request = ReadRequest {
        rs: None,
        headers: Default::default(),
    };
    let object = ObjectRef::new("bucket", object);
    let read = objects
        .get_object_n_info(&Ctx::background(), object, request, options())
        .await;
    let mut content = Vec::new();
    read.expect("readable")
        .reader
        .read_to_end(&mut content)
        .await
        .expect("read");
    content
}

/// An upload of a part of the smallest size and a short last part.
async fn two_parts(objects: &dyn ObjectLayer, upload: UploadRef<'_>) -> (PartInfo, PartInfo) {
    let first = put_part(objects, upload, 1, &vec![b'a'; PART])
        .await
        .expect("the first part");
    let second = put_part(objects, upload, 2, b"tail").await.expect("the second part");
    (first, second)
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_are_listed_in_pages() {
    let server = server("uploads-pages").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let id = started(&*objects, "large").await;
    let upload = UploadRef::new("bucket", "large", &id);
    two_parts(&*objects, upload).await;
    assert_eq!(parts_page(&*objects, upload, 0, 1).await, (vec![1], true));
    assert_eq!(parts_page(&*objects, upload, 1, 10).await, (vec![2], false));
    let information = objects.get_multipart_info(&Ctx::background(), upload, options()).await;
    assert_eq!(information.expect("known").upload_id, id);
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_are_put_together_only_as_they_were_written() {
    let server = server("uploads-together").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let id = started(&*objects, "large").await;
    let upload = UploadRef::new("bucket", "large", &id);
    let (first, second) = two_parts(&*objects, upload).await;
    let mut wrong = completion(&[&first, &second]);
    wrong[1].e_tag = "0".repeat(32);
    assert!(!refused(&*objects, upload, wrong).await.is_empty());
    assert!(
        !refused(&*objects, upload, completion(&[&second, &first]))
            .await
            .is_empty()
    );
    let done = objects
        .complete_multipart_upload(&ctx, upload, completion(&[&first, &second]), options())
        .await;
    assert_eq!(done.expect("put together").size, PART as i64 + 4);
    let content = content_of(&*objects, "large").await;
    assert!(content.len() == PART + 4 && content.ends_with(b"atail"));
    assert!(
        objects.get_multipart_info(&ctx, upload, options()).await.is_err(),
        "the upload is over"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn small_parts_and_unknown_uploads_are_refused() {
    let server = server("uploads-refused").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let id = started(&*objects, "small").await;
    let upload = UploadRef::new("bucket", "small", &id);
    let first = put_part(&*objects, upload, 1, b"too small").await.expect("written");
    let second = put_part(&*objects, upload, 2, b"tail").await.expect("written");
    assert!(
        !refused(&*objects, upload, completion(&[&first, &second]))
            .await
            .is_empty()
    );
    objects
        .abort_multipart_upload(&ctx, upload, options())
        .await
        .expect("aborted");
    assert!(put_part(&*objects, upload, 3, b"late").await.is_err());
    let page = PartsPage {
        part_number_marker: 0,
        max_parts: 10,
    };
    assert!(objects.list_object_parts(&ctx, upload, page, options()).await.is_err());
    assert!(objects.abort_multipart_upload(&ctx, upload, options()).await.is_err());
    assert!(!refused(&*objects, upload, completion(&[&first])).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_uploads_of_an_object_are_listed_after_the_marker() {
    let server = server("uploads-listed").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let mut ids = [started(&*objects, "object").await, started(&*objects, "object").await];
    let (order, _) = listed_from_the_start(&*objects, 10).await;
    let mut sorted = order.clone();
    sorted.sort();
    ids.sort();
    assert_eq!(sorted, ids);
    // the key marker is the object itself: the listing goes on after the upload of the marker
    assert_eq!(listed(&*objects, &order[0], 10).await, (vec![order[1].clone()], false));
    assert_eq!(listed(&*objects, &order[1], 10).await, (Vec::new(), false));
    assert_eq!(
        listed_from_the_start(&*objects, 1).await,
        (vec![order[0].clone()], true)
    );
}

fn fail_two(faults: &DriveFaults, op: Op) {
    faults.inject(Rule::failing(op, 0));
    faults.inject(Rule::failing(op, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_or_a_part_without_its_drives_is_refused_and_can_be_repeated() {
    let (server, faults) = faulty_server("uploads-faults").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    fail_two(&faults, Op::WriteMetadata);
    let new = objects
        .new_multipart_upload(&Ctx::background(), "bucket", "object", options())
        .await;
    assert!(new.is_err());
    faults.clear();
    let id = started(&*objects, "object").await;
    let upload = UploadRef::new("bucket", "object", &id);
    fail_two(&faults, Op::CreateFile);
    assert!(put_part(&*objects, upload, 1, b"data").await.is_err());
    faults.clear();
    put_part(&*objects, upload, 1, b"data").await.expect("written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_completion_without_its_drives_is_refused_and_leaves_no_object() {
    let (server, faults) = faulty_server("uploads-rename").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let id = started(&*objects, "object").await;
    let upload = UploadRef::new("bucket", "object", &id);
    let part = put_part(&*objects, upload, 1, b"data").await.expect("written");
    fail_two(&faults, Op::RenameData);
    assert!(!refused(&*objects, upload, completion(&[&part])).await.is_empty());
    faults.clear();
    assert!(
        objects
            .get_object_info(&Ctx::background(), "bucket", "object", options())
            .await
            .is_err()
    );
}
