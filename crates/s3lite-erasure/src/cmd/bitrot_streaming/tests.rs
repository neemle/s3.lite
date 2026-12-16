use super::{
    BitrotRingReader, RingSink, ShardFileSpec, ShardSink, ShardWriter, ioutil, new_bitrot_writer,
    new_streaming_bitrot_writer_buffer, ringbuffer, shard_framing, stored_file_size,
};
use crate::cmd::{ShardIo, default_byte_pool};
use crate::drive_tests::MemoryDrive;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_stored_model::ShardError;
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

// The shard file of the blocks "abcd", "efgh" and "ij": each block behind its keyed HighwayHash-256. The hashes were
// computed with an implementation of HighwayHash independent of the server's, which also reproduces the chain of the
// start-up self test.
const FRAMED: &str = concat!(
    "63c05b861c8bebd7e91439d8aa0bfc999991b1491f0192355bbf1e22ffed0644",
    "61626364",
    "2adf9cb7d9c2738970171f93ee9d0040955468c7f16b695d7da25cc1aa883827",
    "65666768",
    "d1b63986c2d5c56d6fa72be5b53442abd96002aa904676b8d5b8ba91d460d711",
    "696a",
);

async fn write_blocks(writer: &mut ShardWriter) {
    for block in [b"abcd".as_slice(), b"efgh", b"ij"] {
        writer.write(block).await.unwrap();
    }
    writer.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shard_file_is_byte_for_byte_the_framing_of_the_format() {
    let drive = Arc::new(MemoryDrive::default());
    let file = ShardFileSpec { origvolume: "bucket", volume: "bucket", file_path: "object/part.1", length: 10, shard_size: 4 };
    // the drive refuses a file whose length is not the announced one
    let mut writer = new_bitrot_writer(drive.clone(), &file, ShardIo::standalone(Duration::from_secs(10)));
    write_blocks(&mut writer).await;
    let stored = drive.read_all(&Ctx::background(), "bucket".into(), "object/part.1".into()).await.unwrap();
    assert_eq!(hex::encode(&stored), FRAMED);

    let inline = Arc::new(std::sync::Mutex::new(Vec::new()));
    write_blocks(&mut new_streaming_bitrot_writer_buffer(inline.clone(), 4)).await;
    assert_eq!(hex::encode(&*inline.lock().unwrap()), FRAMED);
}

#[test]
fn the_announced_length_of_a_shard_file_counts_one_hash_for_every_block() {
    let framing = shard_framing(4);
    let announced = [0, 1, 4, 5, 10, -1].map(|length| stored_file_size(&framing, length));
    assert_eq!(announced, [0, 33, 36, 69, 106, -1]);
    assert_eq!(stored_file_size(&shard_framing(0), 10), -1);
}

#[tokio::test]
async fn a_shard_size_that_admits_no_block_is_refused_at_the_first_write() {
    let inline = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut writer = new_streaming_bitrot_writer_buffer(inline.clone(), 0);
    let error = writer.write(b"a").await.unwrap_err();
    assert_eq!(error.downcast_ref::<ShardError>(), Some(&ShardError::Invalid("block size not positive")));
    assert!(inline.lock().unwrap().is_empty());
}
