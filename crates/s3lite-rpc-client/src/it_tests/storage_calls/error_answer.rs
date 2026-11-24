use crate::it_tests::common::*;
use s3lite_ports::ports::storage::*;
use crate::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ctx::Ctx;
use std::sync::{Arc, Mutex};
use crate::it_tests::storage_calls::constants::{DISK, REST_DISK};
use crate::it_tests::storage_calls::serve_metadata::pair;
use crate::it_tests::storage_calls::scanner_rest::{check_failed_bulk_calls, check_failed_file_reads, check_failed_part_reads, error_answers};

async fn check_failed_append_and_versions(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    // an append reads no answer body: only the status of the response can fail it
    assert_eq!(api.append_file(ctx, "vol".into(), "obj".into(), vec![1]).await.is_err(), call_fails(label), "{label}");
    let errors = api.delete_versions(ctx, "vol".into(), vec![FileInfoVersions::default()], DeleteOptions::default()).await;
    assert!(errors[0].is_some(), "{label}");
}

// The answers whose call already fails: the transport cannot hand the body over (a status, a body that is cut or damaged).
fn call_fails(label: &str) -> bool {
    matches!(label, "http 500" | "cut body" | "bad chunks")
}

// The calls that stream a file and the one that sends it: the answer of the drive decides.
async fn check_failed_file_streams(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    assert_eq!(api.read_file_stream(ctx, StoragePath::new("vol", "obj"), 0, 8).await.is_err(), call_fails(label), "{label}");
    // a body that is shorter than the buffer is an unexpected end, whatever it holds
    let mut buffer = [0u8; 4096];
    assert!(api.read_file(ctx, StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buffer }, None).await.is_err(), "{label}");
    let mut source = std::io::Cursor::new(b"data".to_vec());
    let created = api.create_file(ctx, String::new(), StoragePath::new("vol", "obj"), FileSource { size: 4, reader: &mut source }).await;
    assert_eq!(created.is_err(), label != "garbage msgp", "{label}");
}

async fn check_error_answer(answer: Reply, label: &str) {
    let reply = Arc::new(Mutex::new(Some(answer)));
    let responder = reply.clone();
    let server = FakeServer::start(move |_| {
        let guard = responder.lock().unwrap();
        let reply = guard.as_ref().unwrap();
        Reply { status: reply.status, body: reply.body.clone(), raw: reply.raw }
    })
    .await;
    let client = storage_client(&server, REST_DISK, false).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    check_failed_file_reads(api, &ctx, label).await;
    check_failed_part_reads(api, &ctx, label).await;
    check_failed_bulk_calls(api, &ctx, label).await;
    check_failed_append_and_versions(api, &ctx, label).await;
    check_failed_file_streams(api, &ctx, label).await;
}

// a peer that is gone: every call fails, and a delete of several versions fails for each of them
async fn check_gone_peer() {
    let gone = dead_addr();
    let client = storage_client_at(&gone.to_string(), REST_DISK, false).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let errors = api.delete_versions(&ctx, "vol".into(), vec![FileInfoVersions::default(), FileInfoVersions::default()], DeleteOptions::default()).await;
    assert!(errors.iter().all(Option::is_some));
    let cancelled = Ctx::background().child();
    cancelled.cancel();
    let errors = api.delete_versions(&cancelled, "vol".into(), vec![FileInfoVersions::default()], DeleteOptions::default()).await;
    assert!(errors[0].is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rest_calls_report_an_error_answer_a_broken_body_and_a_peer_that_is_gone() {
    for (answer, label) in error_answers() {
        check_error_answer(answer, label).await;
    }
    check_gone_peer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_disk_info_and_the_bulk_file_calls_are_the_same_through_the_trait_object() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    STORAGE_DISK_INFO_RPC
        .register_handler(&grid.managers[1], Arc::new(|_: &mut DiskInfoOptions| (DiskInfo { id: "disk-x".into(), ..Default::default() }, None)), &[DISK])
        .unwrap();
    assert_eq!(api.disk_info(&Ctx::background(), DiskInfoOptions::default()).await.unwrap().id, "disk-x");
    grid.cleanup();

    // the REST calls: the data of a file in and out
    let server = FakeServer::start(|seen| if seen.path.ends_with(STORAGE_REST_METHOD_CREATE_FILE) { Reply::ok(&[32, 0]) } else { Reply::ok(b"abcdef") }).await;
    let client = storage_client(&server, DISK, false).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let mut buffer = [0u8; 6];
    let mut verifier = s3lite_types::reloc::erasure::new_bitrot_verifier(s3lite_types::reloc::erasure::SHA256, vec![1, 2, 3]);
    assert_eq!(api.read_file(&ctx, StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buffer }, Some(&mut verifier)).await.unwrap(), 6);
    assert_eq!(&buffer, b"abcdef");
    let mut source = std::io::Cursor::new(b"data".to_vec());
    api.create_file(&ctx, String::new(), StoragePath::new("vol", "obj"), FileSource { size: 4, reader: &mut source }).await.unwrap();
    let mut stream = api.read_file_stream(&ctx, StoragePath::new("vol", "obj"), 0, 6).await.unwrap();
    let mut body = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut body).await.unwrap();
    assert_eq!(body, b"abcdef");
    let seen = server.calls();
    assert_eq!(seen[0].query.get(STORAGE_REST_BITROT_HASH).map(String::as_str), Some("010203"));
}
