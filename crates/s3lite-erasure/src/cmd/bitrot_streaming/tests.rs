use super::{
    BitrotRingReader, RingSink, ShardFileSpec, ShardSink, ShardWriter, ioutil, new_bitrot_writer,
    new_streaming_bitrot_reader, new_streaming_bitrot_writer_buffer, ringbuffer, shard_framing, stored_file_size,
    ShardReadSpec,
};
use crate::cmd::{ReadAt, ShardIo, default_byte_pool, new_erasure};
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::ShardGeometry;
use s3lite_v1_shards::V1Shards;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::HIGHWAY_HASH256_S;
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

fn read_spec(till_offset: i64) -> ShardReadSpec<'static> {
    ShardReadSpec { volume: "bucket", file_path: "object/part.1", till_offset, algo: HIGHWAY_HASH256_S, shard_size: 4 }
}

async fn stored_on_a_drive(file: &[u8]) -> Arc<MemoryDrive> {
    let drive = Arc::new(MemoryDrive::default());
    drive.write_all(&Ctx::background(), "bucket".into(), "object/part.1".into(), file.to_vec()).await.unwrap();
    drive
}

// The blocks a reader of the shard file gives before it fails, read from the drive or from the inline data.
async fn read_blocks(file: &[u8], inline: bool) -> (Vec<u8>, Option<crate::prelude::Error>) {
    let drive = stored_on_a_drive(if inline { b"" } else { file }).await;
    let data = if inline { file.to_vec() } else { Vec::new() };
    let mut reader = new_streaming_bitrot_reader(drive, data, &read_spec(10));
    let mut blocks = Vec::new();
    for (offset, length) in [(0, 4), (4, 4), (8, 2)] {
        let mut block = vec![0; length];
        if let Err(error) = reader.read_at(&mut block, offset).await {
            return (blocks, Some(error));
        }
        blocks.extend_from_slice(&block);
    }
    (blocks, None)
}

#[tokio::test]
async fn the_pinned_shard_file_reads_back_from_a_drive_and_from_inline_data() {
    let file = hex::decode(FRAMED).unwrap();
    for inline in [false, true] {
        let (blocks, error) = read_blocks(&file, inline).await;
        assert_eq!(blocks, b"abcdefghij");
        assert!(error.is_none(), "{error:?}");
    }
}

#[tokio::test]
async fn a_damaged_block_is_corrupt_and_a_cut_one_ends_unexpectedly() {
    let file = hex::decode(FRAMED).unwrap();
    for inline in [false, true] {
        // a byte of the second hash, then of the second block
        for at in [36, 68] {
            let mut damaged = file.clone();
            damaged[at] ^= 1;
            let (blocks, error) = read_blocks(&damaged, inline).await;
            assert_eq!(blocks, b"abcd");
            assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileCorrupt));
        }
        // the end inside the second hash, then inside the second block
        for length in [40, 70] {
            let (blocks, error) = read_blocks(&file[..length], inline).await;
            assert_eq!(blocks, b"abcd");
            assert!(s3lite_errkit::is_unexpected_eof(&error.unwrap()));
        }
    }
}

#[tokio::test]
async fn a_reader_asks_for_the_shard_file_up_to_the_block_it_is_read_to() {
    let drive = stored_on_a_drive(&hex::decode(FRAMED).unwrap()).await;
    let mut reader = new_streaming_bitrot_reader(drive.clone(), Vec::new(), &read_spec(4));
    let mut block = [0; 4];
    reader.read_at(&mut block, 0).await.unwrap();
    assert_eq!(&block, b"abcd");
    let error = reader.read_at(&mut block, 4).await.unwrap_err();
    assert!(s3lite_errkit::is_unexpected_eof(&error));

    // a reader that starts at a later block opens the file at that block
    let mut reader = new_streaming_bitrot_reader(drive, Vec::new(), &read_spec(10));
    reader.read_at(&mut block, 4).await.unwrap();
    assert_eq!(&block, b"efgh");
}

// The bytes of a shard file: the data and the 32 bytes of the hash in front of every shard.
fn framed_length(size: i64, shard_size: i64) -> i64 {
    size + (size + shard_size - 1) / shard_size * 32
}

// The shard format and the size the drives check a part file against must agree on the length of a shard file.
#[test]
fn the_format_and_the_drive_check_agree_on_the_length_of_every_shard_file() {
    for shard_size in [1, 3, 4, 1024, 87_382, 524_288, 1_048_576] {
        let framing = shard_framing(shard_size);
        for size in [0, 1, shard_size - 1, shard_size, shard_size + 1, 3 * shard_size, 3 * shard_size + 7] {
            let checked = framed_length(size, shard_size);
            assert_eq!(stored_file_size(&framing, size), checked, "{size} by {shard_size}");
        }
    }
}

#[test]
fn a_coder_of_every_geometry_gives_the_length_the_drive_check_expects_for_a_part() {
    let block_sizes = [7, 1_048_576, 10_485_760];
    for (data_shards, parity_shards) in [(1u8, 0u8), (2, 1), (4, 2), (12, 4)] {
        for block_size in block_sizes {
            let erasure = new_erasure(&Ctx::background(), data_shards.into(), parity_shards.into(), block_size).unwrap();
            let coder = V1Shards.coder(ShardGeometry { data_shards, parity_shards, block_size }).unwrap();
            for stored in [0, 1, block_size - 1, block_size, block_size + 1, 5 * block_size + 3] {
                let data = erasure.shard_file_size(stored).unwrap();
                let checked = framed_length(data, erasure.shard_size().unwrap());
                let format = coder.file_length(Some(stored as u64)).unwrap();
                assert_eq!(format, Some(checked as u64), "{stored} of {data_shards}+{parity_shards} by {block_size}");
            }
        }
    }
}
