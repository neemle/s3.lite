//! Multipart uploads on a server of four drives: parts written, listed, checked and put together, and what a failing
//! drive does to each step.

use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
use s3lite_ports::ports::object::{ListUploadsArgs, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::{TestServer, reader_of};
use s3lite_types::cmd::{CompletePart, PartInfo};
use tokio::io::AsyncReadExt;

const PART: usize = 5 << 20;

fn options() -> ObjectOptions {
    ObjectOptions::default()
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

#[tokio::test(flavor = "multi_thread")]
async fn parts_are_listed_in_pages_and_put_together() {
    let server = TestServer::start("uploads-parts").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let id = started(&*objects, "large").await;
    let upload = UploadRef::new("bucket", "large", &id);
    let first = put_part(&*objects, upload, 1, &vec![b'a'; PART])
        .await
        .expect("the first part");
    let second = put_part(&*objects, upload, 2, b"tail").await.expect("the second part");
    let page = PartsPage {
        part_number_marker: 0,
        max_parts: 1,
    };
    let listed = objects
        .list_object_parts(&ctx, upload, page, options())
        .await
        .expect("listed");
    assert_eq!(
        (listed.parts.len(), listed.is_truncated, listed.next_part_number_marker),
        (1, true, 1)
    );
    let page = PartsPage {
        part_number_marker: 1,
        max_parts: 10,
    };
    let rest = objects
        .list_object_parts(&ctx, upload, page, options())
        .await
        .expect("listed");
    assert_eq!(
        (rest.parts.len(), rest.is_truncated, rest.parts[0].part_number),
        (1, false, 2)
    );
    let information = objects
        .get_multipart_info(&ctx, upload, options())
        .await
        .expect("known");
    assert_eq!(information.upload_id, id);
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
    let request = ReadRequest {
        rs: None,
        headers: Default::default(),
    };
    let read = objects
        .get_object_n_info(&ctx, ObjectRef::new("bucket", "large"), request, options())
        .await;
    let mut content = Vec::new();
    read.expect("readable")
        .reader
        .read_to_end(&mut content)
        .await
        .expect("read");
    assert!(content.len() == PART + 4 && content.ends_with(b"atail"));
    assert!(
        objects.get_multipart_info(&ctx, upload, options()).await.is_err(),
        "the upload is over"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn small_parts_and_unknown_uploads_are_refused() {
    let server = TestServer::start("uploads-refused").await;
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
    let server = TestServer::start("uploads-listed").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let mut ids = [started(&*objects, "object").await, started(&*objects, "object").await];
    ids.sort();
    let args = |upload_id_marker, max_uploads| ListUploadsArgs {
        bucket: "bucket",
        prefix: "object",
        key_marker: "",
        upload_id_marker,
        delimiter: "",
        max_uploads,
    };
    let all = objects
        .list_multipart_uploads(&ctx, args("", 10))
        .await
        .expect("listed");
    assert_eq!((all.uploads.len(), all.is_truncated), (2, false));
    let one = objects.list_multipart_uploads(&ctx, args("", 1)).await.expect("listed");
    assert_eq!((one.uploads.len(), one.is_truncated), (1, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_without_its_drives_is_refused_and_can_be_repeated() {
    let (server, faults) = TestServer::start_faulty("uploads-faults").await;
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let fail = |op| {
        faults.inject(Rule::failing(op, 0));
        faults.inject(Rule::failing(op, 1));
    };
    fail(Op::WriteMetadata);
    assert!(
        objects
            .new_multipart_upload(&ctx, "bucket", "object", options())
            .await
            .is_err()
    );
    faults.clear();
    let id = started(&*objects, "object").await;
    let upload = UploadRef::new("bucket", "object", &id);
    fail(Op::CreateFile);
    assert!(put_part(&*objects, upload, 1, &vec![b'x'; PART]).await.is_err());
    faults.clear();
    let part = put_part(&*objects, upload, 1, b"data").await.expect("written");
    fail(Op::RenameData);
    assert!(!refused(&*objects, upload, completion(&[&part])).await.is_empty());
    faults.clear();
    let done = objects
        .complete_multipart_upload(&ctx, upload, completion(&[&part]), options())
        .await;
    assert_eq!(done.expect("put together").size, 4);
}
