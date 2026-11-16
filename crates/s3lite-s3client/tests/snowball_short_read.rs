//! Regression (DOS-83 batch replicate): S3 client's PutObjectsSnowball with SkipErrs. An entry whose content is
//! shorter than its Size (the SSE-S3 case: the listing size is the encrypted size, the reader yields the decrypted
//! bytes) is skipped in the loop, but Go's archive/tar writer then fails at the next header / the final Flush with
//! `archive/tar: missed writing N bytes`, so the WHOLE archive fails and batch replicate falls back to sending the
//! objects one by one. The port used to drop the entry silently and upload the rest as a success.
//! The failure happens before any request is made: no server is needed.
use s3lite_time::Timestamp;
use s3lite_s3client::{self as s3_client, credentials};

fn client() -> s3_client::Client {
    s3_client::New(
        "127.0.0.1:1",
        s3_client::Options::<()> { Creds: credentials::NewStaticV4("a", "b", ""), Secure: false, ..Default::default() },
    )
    .expect("client")
}

fn obj(key: &str, size: i64, body: Vec<u8>) -> s3_client::SnowballObject {
    s3_client::SnowballObject { Key: key.into(), Size: size, ModTime: Timestamp::now(), Content: Box::new(body), ..Default::default() }
}

async fn run(skip_errs: bool, objs: Vec<s3_client::SnowballObject>) -> Result<(), String> {
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    for o in objs {
        tx.send(o).await.unwrap();
    }
    drop(tx);
    client()
        .PutObjectsSnowball(&(), "bkt", s3_client::SnowballOptions { SkipErrs: skip_errs, InMemory: true, ..Default::default() }, rx)
        .await
        .map_err(|e| e.to_string())
}

#[tokio::test]
async fn short_entry_in_the_middle_fails_the_archive_with_skip_errs() {
    let e = run(true, vec![obj("a", 5, b"hello".to_vec()), obj("sse", 100, vec![7u8; 60]), obj("b", 3, b"xyz".to_vec())]).await.unwrap_err();
    assert_eq!(e, "archive/tar: missed writing 40 bytes");
}

#[tokio::test]
async fn short_last_entry_fails_the_archive_with_skip_errs() {
    let e = run(true, vec![obj("a", 5, b"hello".to_vec()), obj("sse", 100, vec![7u8; 60])]).await.unwrap_err();
    assert_eq!(e, "archive/tar: missed writing 40 bytes");
}

#[tokio::test]
async fn short_entry_without_skip_errs_is_the_unexpected_eof() {
    let e = run(false, vec![obj("sse", 100, vec![7u8; 60])]).await.unwrap_err();
    assert!(e.contains("unexpected EOF"), "{e}");
}
