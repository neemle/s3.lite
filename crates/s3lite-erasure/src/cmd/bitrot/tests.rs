use super::*;

#[test]
fn a_checksum_that_differs_is_reported_with_both_values_and_stops_the_start_up() {
    let mut table = BITROT_SELF_TEST_SUMS.to_vec();
    table.push((SHA256, "00"));
    let error = check_bitrot_sums(&table).unwrap_err().to_string();
    assert!(
        error.contains("selftest checksum mismatch") && error.contains("want 00"),
        "{error}"
    );
}

#[test]
fn a_checksum_that_is_not_hex_is_reported() {
    let error = check_bitrot_sums(&[(SHA256, "zz")]).unwrap_err().to_string();
    assert!(error.contains("failed to decode") && error.contains("zz"), "{error}");
}

#[test]
fn the_checksums_of_the_table_are_the_ones_the_algorithms_compute() {
    bitrot_self_test().unwrap();
}

#[tokio::test]
async fn inline_shards_frame_each_block_and_refuse_any_data_after_the_tail() {
    use crate::cmd::bitrot_streaming::new_streaming_bitrot_writer_buffer;
    use s3lite_types::reloc::erasure::{BitrotStreamSpec, bitrot_verify};
    use std::io::Cursor;
    use std::sync::Mutex;

    let buffer = Arc::new(Mutex::new(Vec::new()));
    let mut writer = new_streaming_bitrot_writer_buffer(buffer.clone(), 4);
    writer.write(b"").await.unwrap();
    assert!(buffer.lock().unwrap().is_empty());
    let error = writer.write(b"oversize").await.unwrap_err();
    assert_eq!(error.to_string(), "unexpected bitrot buffer size");
    assert!(buffer.lock().unwrap().is_empty());

    writer.write(b"abcd").await.unwrap();
    writer.write(b"ef").await.unwrap();
    let framed = buffer.lock().unwrap().clone();
    writer.write(b"").await.unwrap();
    let error = writer.write(b"late").await.unwrap_err();
    assert_eq!(error.to_string(), "bitrot write not allowed");
    writer.close().await.unwrap();
    assert_eq!(*buffer.lock().unwrap(), framed);
    assert_eq!(framed.len(), 70);
    assert_eq!(&framed[32..36], b"abcd");
    assert_eq!(&framed[68..], b"ef");

    let verify = || BitrotStreamSpec {
        want_size: 70,
        part_size: 6,
        shard_size: 4,
        algo: HIGHWAY_HASH256_S,
    };
    bitrot_verify(&mut Cursor::new(&framed), verify(), &[]).await.unwrap();
    let mut damaged = framed;
    damaged[32] = b'X';
    let error = bitrot_verify(&mut Cursor::new(damaged), verify(), &[])
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt));
}

#[tokio::test]
async fn closing_inline_shards_keeps_the_result_by_writer_slot() {
    use crate::cmd::bitrot_streaming::new_streaming_bitrot_writer_buffer;
    use std::sync::Mutex;

    let output = Arc::new(Mutex::new(Vec::new()));
    let mut writer = new_streaming_bitrot_writer_buffer(output.clone(), 4);
    writer.write(b"tail").await.unwrap();
    let mut slots = [None, Some(writer), None];
    let errors = close_bitrot_writers(&mut slots).await;
    assert_eq!(errors.len(), 3);
    assert!(s3lite_errkit::has(
        errors[0].as_ref().unwrap(),
        &StorageError::DiskNotFound
    ));
    assert!(errors[1].is_none());
    assert!(s3lite_errkit::has(
        errors[2].as_ref().unwrap(),
        &StorageError::DiskNotFound
    ));
    assert_eq!(&output.lock().unwrap()[32..], b"tail");
}

#[tokio::test]
async fn closing_shard_readers_visits_every_present_reader_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Reader(Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl ReadAt for Reader {
        async fn read_at(&mut self, _: &mut [u8], _: i64) -> Result<usize> {
            bail!("closing a reader should not request data");
        }

        async fn close(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let first = Arc::new(AtomicUsize::new(0));
    let second = Arc::new(AtomicUsize::new(0));
    let mut slots: [Option<Box<dyn ReadAt>>; 3] = [
        Some(Box::new(Reader(first.clone()))),
        None,
        Some(Box::new(Reader(second.clone()))),
    ];
    close_bitrot_readers(&mut slots).await;
    assert_eq!(first.load(Ordering::SeqCst), 1);
    assert_eq!(second.load(Ordering::SeqCst), 1);
}
