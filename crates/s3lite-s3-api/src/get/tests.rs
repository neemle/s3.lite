use bytes::Bytes;
use futures::StreamExt;
use tokio::sync::mpsc;
use super::*;

#[tokio::test]
async fn a_read_that_fails_at_once_is_an_error() {
    let (sender, receiver) = mpsc::channel(4);
    sender.send(Err(std::io::Error::other("insufficient read quorum"))).await.unwrap();
    assert!(after_first_block(receiver).await.is_err());
}

#[tokio::test]
async fn the_first_block_stays_in_front_of_the_rest() {
    let (sender, receiver) = mpsc::channel(4);
    sender.send(Ok(Bytes::from_static(b"ab"))).await.unwrap();
    sender.send(Err(std::io::Error::other("lost shard"))).await.unwrap();
    drop(sender);
    let items: Vec<_> = after_first_block(receiver).await.unwrap().collect().await;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].as_ref().unwrap(), &Bytes::from_static(b"ab"));
    assert!(items[1].is_err());
}

#[tokio::test]
async fn an_empty_object_is_an_empty_stream() {
    let (sender, receiver) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    drop(sender);
    assert_eq!(after_first_block(receiver).await.unwrap().count().await, 0);
}
