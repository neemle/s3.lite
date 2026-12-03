use super::*;

#[tokio::test]
async fn a_restarted_worker_takes_up_the_shared_receiving_end_and_sees_the_queue_close() {
    let queue = SharedQueue::<&str>::new(2);
    queue.sender.send("first").await.unwrap();
    {
        let mut worker = queue.receiver.lock().await;
        assert_eq!(worker.recv().await.as_deref(), Some("first"), "the worker of the pool reads what the sender put in");
    }
    queue.sender.send("second").await.unwrap();
    drop(queue.sender);

    let mut restarted = queue.receiver.lock().await;
    assert_eq!(restarted.recv().await.as_deref(), Some("second"), "a restarted worker takes up the same receiving end");
    assert!(restarted.recv().await.is_none(), "the queue is over once the sending end is gone");
}