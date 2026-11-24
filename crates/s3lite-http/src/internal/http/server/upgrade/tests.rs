use super::UpgradedIoAdapter;
use s3lite_ctx::Ctx;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn a_taken_over_connection_passes_data_and_flushes_and_ends_the_context_when_dropped() {
    let (inner, mut peer) = tokio::io::duplex(1024);
    let ctx = Ctx::background().child();
    let mut adapter = UpgradedIoAdapter { inner: Box::new(inner), cancel: Some(ctx.clone()) };
    adapter.write_all(b"to the peer").await.unwrap();
    adapter.flush().await.unwrap();
    let mut seen = [0u8; 11];
    peer.read_exact(&mut seen).await.unwrap();
    assert_eq!(&seen, b"to the peer");
    peer.write_all(b"back").await.unwrap();
    let mut back = [0u8; 4];
    adapter.read_exact(&mut back).await.unwrap();
    adapter.shutdown().await.unwrap();
    assert!(ctx.err().is_none());
    drop(adapter);
    assert!(ctx.err().is_some(), "dropping the connection ends its context");
}

#[tokio::test]
async fn an_adapter_without_a_context_just_drops() {
    let (inner, _peer) = tokio::io::duplex(8);
    drop(UpgradedIoAdapter { inner: Box::new(inner), cancel: None });
}
