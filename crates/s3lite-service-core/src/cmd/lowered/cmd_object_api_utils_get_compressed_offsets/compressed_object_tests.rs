use super::*;
use crate::cmd::AppState;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, ObjectPartInfo};
use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
use tokio::io::AsyncReadExt;

async fn stored_part(data: &[u8]) -> Vec<u8> {
    let (sink, mut stream) = tokio::io::duplex(4096);
    let ((), compressed) = tokio::join!(
        async {
            let mut compressor = s3lite_s2::new_writer(sink, Vec::new());
            assert_eq!(compressor.write_from(data).await.unwrap(), data.len());
            compressor.close().await.unwrap();
        },
        async {
            let mut compressed = Vec::new();
            stream.read_to_end(&mut compressed).await.unwrap();
            compressed
        },
    );
    compressed
}

#[tokio::test]
async fn a_ranged_read_starts_in_the_correct_compressed_multipart_part() {
    let app = AppState::new();
    let first = b"first part";
    let second = b"second part";
    let stored_first = stored_part(first).await;
    let stored_second = stored_part(second).await;
    let object = ObjectInfo {
        name: "report.txt".into(),
        bucket: "reports".into(),
        size: (stored_first.len() + stored_second.len()) as i64,
        actual_size: Some((first.len() + second.len()) as i64),
        parts: vec![
            ObjectPartInfo { number: 1, size: stored_first.len() as i64, actual_size: first.len() as i64, ..Default::default() },
            ObjectPartInfo { number: 2, size: stored_second.len() as i64, actual_size: second.len() as i64, ..Default::default() },
        ],
        user_defined: HashMap::from([(
            format!("{RESERVED_METADATA_PREFIX}compression"),
            COMPRESSION_ALGORITHM_V2.into(),
        )]),
        ..Default::default()
    };
    let headers = ::http::HeaderMap::new();
    let range = HTTPRangeSpec { start: first.len() as i64 + 1, end: first.len() as i64 + 4, ..Default::default() };
    let (mut wrap, stored_offset, stored_length) =
        new_get_object_reader(app.host_ports(), Some(range), object.clone(), &ObjectOptions::default(), &headers).await.unwrap();
    assert_eq!((stored_offset, stored_length), (stored_first.len() as i64, stored_second.len() as i64));

    let cleanup_count = Arc::new(AtomicUsize::new(0));
    let cleanup = cleanup_count.clone();
    let mut reader = wrap(
        Box::new(Cursor::new(stored_second.clone())),
        &headers,
        vec![Box::new(move || { cleanup.fetch_add(1, Ordering::Relaxed); })],
    ).await.unwrap();
    let mut contents = Vec::new();
    reader.reader.read_to_end(&mut contents).await.unwrap();

    assert_eq!(contents, &second[1..5]);
    assert_eq!(reader.obj_info.size, 4);
    assert_eq!(cleanup_count.load(Ordering::Relaxed), 0);
    reader.close().unwrap();
    assert_eq!(cleanup_count.load(Ordering::Relaxed), 1);

    let options = ObjectOptions { part_number: 2, ..Default::default() };
    let (mut exact, offset, length) = new_get_object_reader(app.host_ports(), None, object, &options, &headers).await.unwrap();
    assert_eq!((offset, length), (stored_first.len() as i64, stored_second.len() as i64));
    let mut exact = exact(Box::new(Cursor::new(stored_second)), &headers, Vec::new()).await.unwrap();
    contents.clear();
    exact.reader.read_to_end(&mut contents).await.unwrap();
    assert_eq!(contents, second);
}

#[tokio::test]
async fn a_large_compressed_get_reads_ahead_and_returns_the_entire_plaintext_stream() {
    use crate::cmd::COMP_READ_AHEAD_SIZE;

    let app = AppState::new();
    let part_size = 5 << 20;
    let parts = (COMP_READ_AHEAD_SIZE as usize / part_size) + 1;
    let sample = vec![b'x'; part_size];
    let compressed = stored_part(&sample).await;
    let stored = compressed.repeat(parts);
    let object = ObjectInfo {
        name: "large-report.txt".into(),
        bucket: "reports".into(),
        size: stored.len() as i64,
        actual_size: Some((parts * part_size) as i64),
        parts: (1..=parts).map(|number| ObjectPartInfo {
            number, size: compressed.len() as i64, actual_size: part_size as i64,
            ..Default::default()
        }).collect(),
        user_defined: HashMap::from([(
            format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into(),
        )]),
        ..Default::default()
    };
    let headers = ::http::HeaderMap::new();
    let (mut wrap, offset, length) =
        new_get_object_reader(app.host_ports(), None, object, &ObjectOptions::default(), &headers).await.unwrap();
    assert_eq!((offset, length), (0, stored.len() as i64));
    let mut reader = wrap(Box::new(Cursor::new(stored)), &headers, Vec::new()).await.unwrap();
    let mut block = vec![0; 256 << 10];
    let mut read = 0;
    loop {
        let count = reader.reader.read(&mut block).await.unwrap();
        if count == 0 {
            break;
        }
        assert!(block[..count].iter().all(|&byte| byte == b'x'));
        read += count;
    }
    assert_eq!(read, parts * part_size);
}

#[tokio::test]
async fn a_ranged_read_of_a_part_of_a_damaged_size_is_refused() {
    let app = AppState::new();
    let object = ObjectInfo {
        size: 10,
        actual_size: Some(10),
        parts: vec![ObjectPartInfo { number: 1, size: -1, actual_size: 10, ..Default::default() }],
        user_defined: HashMap::from([(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into())]),
        ..Default::default()
    };
    let range = HTTPRangeSpec { start: 1, end: 4, ..Default::default() };
    let error = new_get_object_reader(app.host_ports(), Some(range), object, &ObjectOptions::default(), &::http::HeaderMap::new())
        .await
        .err()
        .unwrap();
    assert!(format!("{error:#}").contains("negative size (-1)"), "{error:#}");
}
