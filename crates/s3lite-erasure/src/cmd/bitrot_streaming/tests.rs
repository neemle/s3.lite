use super::{BitrotRingReader, RingSink, ShardSink, ioutil, ringbuffer};
use crate::cmd::default_byte_pool;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::{Notify, oneshot};
use tokio_util::task::TaskTracker;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_shard_reports_a_drive_failure_after_it_drains_the_data() {
    let pool = default_byte_pool();
    let buffer = pool.get_value();
    let ring = ringbuffer::new_buffer(buffer.len());
    let drained = TaskTracker::new();
    let (received_data, data_received) = oneshot::channel();
    let finish_write = Arc::new(Notify::new());
    let drive_ring = ring.clone();
    let finish_drive_write = finish_write.clone();
    drained.spawn(async move {
        let mut source = BitrotRingReader(drive_ring.clone());
        let mut data = [0; 5];
        source.read_exact(&mut data).await.unwrap();
        received_data.send(data).unwrap();
        assert_eq!(source.read(&mut [0]).await.unwrap(), 0);
        finish_drive_write.notified().await;
        drive_ring.close_with_error(Some(ringbuffer::RbErr::Other("drive sync failed".into())));
    });
    let writer = ioutil::new_deadline_writer(ring.write_closer(), Duration::from_secs(10));
    let mut sink = ShardSink::Ring(RingSink { writer, ring, drained, buffer, pool });
    sink.write(b"shard").await.unwrap();
    assert_eq!(data_received.await.unwrap(), *b"shard");

    let mut closing = Box::pin(sink.close());
    assert!(futures::poll!(&mut closing).is_pending());
    finish_write.notify_one();
    assert!(closing.await.unwrap_err().to_string().contains("drive sync failed"));
}
