use super::*;

// A send handle that anybody can close: every way a value can be refused hands the value back.
#[tokio::test]
async fn a_value_that_cannot_be_sent_comes_back() {
    let (sender, mut receiver) = mpsc::channel(1);
    let tx = ChanTx::new(sender);
    assert_eq!(tx.try_send(1), Ok(()));
    assert_eq!(tx.try_send(2), Err(2), "full");
    assert_eq!(receiver.recv().await, Some(1));
    assert_eq!(tx.send(3).await, Ok(()));
    assert_eq!(receiver.recv().await, Some(3));
    let permit = tx.reserve().await.expect("room for a value");
    permit.send(4);
    assert_eq!(receiver.recv().await, Some(4));

    // the receiving side is gone
    drop(receiver);
    assert_eq!(tx.try_send(5), Err(5));
    assert_eq!(tx.send(6).await, Err(6));
    assert!(tx.reserve().await.is_none());

    // the handle is closed for everybody who holds it
    let (sender, _receiver) = mpsc::channel(1);
    let tx = ChanTx::new(sender);
    let other = tx.clone();
    tx.close();
    assert_eq!(other.try_send(7), Err(7));
    assert_eq!(other.send(8).await, Err(8));
    assert!(other.reserve().await.is_none());
}
