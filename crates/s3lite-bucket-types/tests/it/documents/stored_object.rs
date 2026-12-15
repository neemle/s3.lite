//! A stored document as it is: an empty one is told from none (see `read_config_object`).
use super::{Read, Store};
use s3lite_bucket_types::{read_config, read_config_object};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;

#[tokio::test]
async fn an_empty_document_is_not_an_absent_one() {
    let ctx = Ctx::background();
    let read = |store: Store| async move { read_config_object(&Ctx::background(), &store, "f", ObjectOptions::default()).await };

    assert!(read(Store::new(Read::Missing)).await.unwrap().is_none(), "no such object");
    let (empty, _) = read(Store::new(Read::Body(Vec::new()))).await.unwrap().expect("the object is there");
    assert!(empty.is_empty());
    let (body, _) = read(Store::new(Read::Body(b"document".to_vec()))).await.unwrap().expect("the object is there");
    assert_eq!(body, b"document");
    assert!(read(Store::new(Read::Fails)).await.is_err());
    assert!(read(Store::new(Read::BrokenBody)).await.is_err());
    // the readers that cannot use an empty document still call it not found
    assert!(read_config(&ctx, &Store::new(Read::Body(Vec::new())), "f").await.is_err());
}
