use super::*;
use crate::cmd::AppState;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, ObjectPartInfo};
use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
use std::collections::HashMap;
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn a_compression_index_starts_a_range_at_its_nearest_compressed_block() {
    let block_size = 1 << 20;
    let mut data = vec![b'a'; block_size];
    data.extend(vec![b'b'; block_size]);
    data.extend(vec![b'c'; block_size]);
    let (sink, mut source) = tokio::io::duplex(64 << 10);
    let (index, stored) = tokio::join!(
        async {
            let mut writer = s3lite_s2::new_writer(sink, vec![s3lite_s2::writer_block_size(block_size)]);
            assert_eq!(writer.write_from(&data[..]).await.unwrap(), data.len());
            let (index, closed) = writer.close_index().await;
            closed.unwrap();
            s3lite_s2::remove_index_headers(&index)
        },
        async {
            let mut stored = Vec::new();
            source.read_to_end(&mut stored).await.unwrap();
            stored
        },
    );
    let object = ObjectInfo {
        size: stored.len() as i64,
        actual_size: Some(data.len() as i64),
        parts: vec![ObjectPartInfo {
            number: 1,
            size: stored.len() as i64,
            actual_size: data.len() as i64,
            index,
            ..Default::default()
        }],
        user_defined: HashMap::from([(
            format!("{RESERVED_METADATA_PREFIX}compression"),
            COMPRESSION_ALGORITHM_V2.to_owned(),
        )]),
        ..Default::default()
    };
    let start = 2 * block_size - 3;
    let end = start + 6;
    let range = HTTPRangeSpec {
        start: start as i64,
        end: end as i64,
        ..Default::default()
    };
    let app = AppState::new();
    let headers = ::http::HeaderMap::new();
    let mut damaged = object.clone();
    damaged.parts[0].index.truncate(5);
    let fallback = CompressedStart::locate(app.host_ports(), &damaged, start as i64, None).await.unwrap();
    assert_eq!((fallback.compressed_offset, fallback.part_skip), (0, start as i64));

    let (mut wrap, offset, length) = new_get_object_reader(
        app.host_ports(),
        Some(range),
        object,
        &ObjectOptions::default(),
        &headers,
    )
    .await
    .unwrap();
    assert!(offset > 0);
    assert_eq!(offset + length, stored.len() as i64);
    let mut ranged = wrap(
        Box::new(Cursor::new(stored[offset as usize..].to_vec())),
        &headers,
        Vec::new(),
    )
    .await
    .unwrap();
    let mut output = Vec::new();
    ranged.reader.read_to_end(&mut output).await.unwrap();
    assert_eq!(output, &data[start..=end]);
}
