//! The reader of a response body (`Object`): async, blocking and closing.
use crate::tests::common::core;
use super::memstore::MemS3;
use crate::{GetObjectOptions, Object};
use s3lite_rt::io::ReadCloser;
use std::io::Read;
use tokio::io::AsyncReadExt;

async fn object_of(s3: &MemS3, data: &[u8]) -> Object {
    s3.put("bucket/o", data);
    core(&s3.fake).get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap().0
}

#[tokio::test]
async fn an_object_reads_in_small_steps_and_reports_closing() {
    let s3 = MemS3::start().await;
    let mut object = object_of(&s3, b"hello world").await;
    assert_eq!(format!("{object:?}"), "Object{..}");
    let mut empty = [0u8; 0];
    assert_eq!(AsyncReadExt::read(&mut object, &mut empty).await.unwrap(), 0, "an empty buffer reads nothing");
    let mut three = [0u8; 3];
    let mut text = Vec::new();
    loop {
        let read = AsyncReadExt::read(&mut object, &mut three).await.unwrap();
        if read == 0 {
            break;
        }
        text.extend_from_slice(&three[..read]);
    }
    assert_eq!(text, b"hello world");
    // a clone shares the state: closing one closes both
    let clone = object.clone();
    object.close().unwrap();
    assert_eq!(object.close().unwrap_err().to_string(), "Object is already closed. Bad file descriptor.");
    assert!(clone.close().is_err());
    assert!(AsyncReadExt::read(&mut object, &mut three).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_blocking_readers_work_on_a_multi_thread_runtime() {
    let s3 = MemS3::start().await;
    let mut object = object_of(&s3, b"blocking").await;
    let mut buffer = [0u8; 4];
    assert_eq!(Read::read(&mut object, &mut buffer).unwrap(), 4);
    assert_eq!(&buffer, b"bloc");
    // the ReadCloser view reads through a clone of the shared state
    assert_eq!(ReadCloser::read_into(&object, &mut buffer).unwrap(), 4);
    assert_eq!(&buffer, b"king");
    assert_eq!(ReadCloser::read_into(&object, &mut buffer).unwrap(), 0);
    ReadCloser::close(&object).unwrap();
    assert!(ReadCloser::close(&object).is_err());
}

#[tokio::test]
async fn the_blocking_reader_needs_a_multi_thread_runtime() {
    let s3 = MemS3::start().await;
    let mut object = object_of(&s3, b"x").await;
    let error = Read::read(&mut object, &mut [0u8; 1]).unwrap_err();
    assert!(error.to_string().contains("needs a multi-thread runtime"), "{error}");
}

#[test]
fn the_blocking_reader_needs_a_runtime_at_all() {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let s3 = runtime.block_on(MemS3::start());
    let mut object = runtime.block_on(object_of(&s3, b"x"));
    let error = Read::read(&mut object, &mut [0u8; 1]).unwrap_err();
    assert!(error.to_string().contains("needs a tokio runtime"), "{error}");
}
